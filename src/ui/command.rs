use super::input::Input;
use super::widget::{MouseTargets, PopupKind, Suggestion};
use crate::event::QuitMethod;
use crate::model::{Completions, Line, PromptMask, Servers};
use crate::{event::Event, tts::TTSController};
use crate::{lua::LuaScript, lua::UiEvent, session::Session, SaveData};
use crossterm::event::{MouseEvent, MouseEventKind};
use log::debug;
use rs_complete::CompletionTree;
use std::collections::HashSet;
use std::sync::{mpsc::Sender, Arc, Mutex};
use std::{mem, thread};

#[derive(Default)]
struct CompletionStepData {
    options: Vec<String>,
    index: usize,
    base: String,
}

impl CompletionStepData {
    fn is_empty(&self) -> bool {
        self.options.is_empty()
    }

    fn set_options(&mut self, base: &str, options: Vec<String>) {
        self.options = options;
        self.base = base.to_string();
    }

    fn clear(&mut self) {
        self.options.clear();
        self.index = 0;
    }

    fn next(&mut self) -> Option<&String> {
        if !self.is_empty() {
            let last_index = self.index;
            self.index = (self.index + 1) % (self.options.len() + 1);
            self.options.get(last_index).or(Some(&self.base))
        } else {
            None
        }
    }
}

struct Suggestions {
    world: Option<String>,
    items: Arc<[Suggestion]>,
}

pub struct CommandBuffer {
    buffer: Vec<char>,
    last_buffer: Vec<char>,
    last_command_enabled: bool,
    cursor_pos: usize,
    completion_tree: CompletionTree,
    completion: CompletionStepData,
    pub(super) mouse: MouseTargets,
    pressed: Option<(u16, u16)>,
    pub(super) popup_enabled: bool,
    pub(super) selected_suggestion: Option<usize>,
    suggestions_hidden: bool,
    suggestions: Option<Suggestions>,
    preview: Option<(String, usize)>,
    pub(crate) picker: Option<Arc<super::widget::Picker>>,
    prompt_mask: PromptMask,
    submitted: Option<(String, usize, PromptMask)>,
    script: std::sync::Weak<Mutex<LuaScript>>,
    tts_ctrl: Arc<Mutex<TTSController>>,
}

impl CommandBuffer {
    pub fn new(
        tts_ctrl: Arc<Mutex<TTSController>>,
        script: Arc<Mutex<LuaScript>>,
        last_command_enabled: bool,
    ) -> Self {
        Self::with_script(tts_ctrl, Arc::downgrade(&script), last_command_enabled)
    }

    pub(crate) fn with_script(
        tts_ctrl: Arc<Mutex<TTSController>>,
        script: std::sync::Weak<Mutex<LuaScript>>,
        last_command_enabled: bool,
    ) -> Self {
        let mut completion = CompletionTree::with_inclusions(&['/', '_']);
        completion.set_min_word_len(3);
        completion.insert(include_str!("../../resources/completions.txt"));
        for server in Servers::load().keys() {
            completion.insert(server);
        }

        Self {
            buffer: vec![],
            last_buffer: vec![],
            last_command_enabled,
            cursor_pos: 0,
            completion_tree: completion,
            completion: CompletionStepData::default(),
            mouse: MouseTargets::default(),
            pressed: None,
            popup_enabled: false,
            selected_suggestion: None,
            suggestions_hidden: false,
            suggestions: None,
            preview: None,
            picker: None,
            prompt_mask: PromptMask::new(),
            submitted: None,
            script,
            tts_ctrl,
        }
    }

    pub(crate) fn apply_ui_event(&mut self, event: UiEvent, world: Option<&str>) {
        match event {
            UiEvent::StepLeft => self.step_left(),
            UiEvent::StepRight => self.step_right(),
            UiEvent::StepToStart => self.move_to_start(),
            UiEvent::StepToEnd => self.move_to_end(),
            UiEvent::StepWordLeft => self.step_word_left(),
            UiEvent::StepWordRight => self.step_word_right(),
            UiEvent::Remove => {
                self.remove();
            }
            UiEvent::DeleteRight => self.delete_right(),
            UiEvent::DeleteToEnd => self.delete_to_end(),
            UiEvent::DeleteFromStart => self.delete_from_start(),
            UiEvent::DeleteWordLeft => self.delete_word_left(),
            UiEvent::DeleteWordRight => self.delete_word_right(),
            UiEvent::Complete => self.complete_in(world),
            UiEvent::InputPreview(text, cursor, picker) => {
                self.picker = picker;
                let pos = cursor.saturating_sub(1).min(text.chars().count());
                self.preview = Some((text.replace(char::is_control, " "), pos));
            }
            _ => {}
        }
    }

    pub(crate) fn sync_dialog(&mut self, session: &Session) -> bool {
        if self.preview.is_some() {
            return false;
        }
        let next = session
            .world_manager
            .lock()
            .unwrap()
            .get_active_world()
            .dialog
            .clone();
        let changed = self.picker.is_some() || next.is_some();
        self.picker = next;
        changed
    }

    pub(crate) fn display_input(&self) -> (String, usize) {
        if let Some(p) = self.picker.as_ref().filter(|_| self.preview.is_none()) {
            let item = p
                .selected
                .and_then(|i| p.items.get(i))
                .or(p.items.first())
                .map_or("", String::as_str);
            let line = format!(
                "[{}] {}{item}",
                p.title,
                if p.query.is_empty() {
                    String::new()
                } else {
                    format!("{} → ", p.query)
                }
            )
            .replace(char::is_control, " ");
            return (line.clone(), line.chars().count());
        }
        if let Some(preview) = &self.preview {
            return preview.clone();
        }
        if self.buffer.is_empty() && !self.last_buffer.is_empty() {
            return (
                self.get_last_command_mask().mask_buffer(&self.last_buffer),
                0,
            );
        }
        (self.get_masked_buffer(), self.get_masked_pos())
    }

    pub(crate) fn cancel_preview(&mut self) {
        self.picker = None;
        if self.preview.take().is_some() {
            if let Some(script) = self.script.upgrade() {
                script.lock().unwrap().clear_input_handler();
            }
        }
    }

    fn preview_key(&mut self, key: &Input, script: &Arc<Mutex<LuaScript>>) -> Option<Event> {
        let dialog = self.picker.is_some() && self.preview.is_none();
        if !dialog {
            self.preview.as_ref()?;
        }
        let target;
        let (name, paste) = match key {
            Input::PickerAction {
                index, activate, ..
            } => {
                target = (index + 1).to_string();
                (
                    if *activate { "select" } else { "focus" }.to_string(),
                    Some(target.as_str()),
                )
            }
            Input::Char(c) => (c.to_string(), None),
            Input::Paste(text) => ("paste".into(), Some(text.as_str())),
            Input::Key(name) if name == "ctrl-g" && !dialog => {
                self.cancel_preview();
                return Some(Event::RefreshInput);
            }
            Input::Key(name) if name == "ctrl-l" || name.starts_with("alt-") => return None,
            Input::Key(name) => (name.clone(), None),
            _ => return None,
        };
        if dialog {
            script.lock().unwrap().dialog_key(&name, paste);
            return Some(Event::RefreshInput);
        }
        let response = script.lock().unwrap().input_key(&name, paste);
        match response {
            Some((text, Some(cursor), picker)) => {
                self.apply_ui_event(UiEvent::InputPreview(text, cursor, picker), None)
            }
            Some((text, None, _)) => {
                self.preview = None;
                self.last_buffer.clear();
                self.set(text);
                return Some(Event::UserInputBuffer(self.get_buffer(), self.get_pos()));
            }
            None => {
                self.preview = None;
                self.picker = None;
            }
        }
        Some(Event::RefreshInput)
    }

    pub fn get_buffer(&self) -> String {
        self.buffer.iter().collect::<String>()
    }

    pub fn get_masked_buffer(&self) -> String {
        self.prompt_mask.mask_buffer(&self.buffer)
    }

    pub fn get_mask(&self) -> &PromptMask {
        &self.prompt_mask
    }

    pub fn get_last_command_mask(&self) -> PromptMask {
        let mut mask = PromptMask::new();
        mask.insert(0, "\x1b[44m".to_string()); // BG blue
        mask.insert(self.last_buffer.len() as i32, "\x1b[0m".to_string());
        mask
    }

    pub fn enable_last_command(&mut self, enabled: bool) {
        self.last_command_enabled = enabled;
        if !enabled {
            self.last_buffer.clear();
        }
    }

    pub fn get_pos(&self) -> usize {
        self.cursor_pos
    }

    /// The cursor position expressed in the coordinate space of
    /// [`Self::get_masked_buffer`].
    ///
    /// `get_pos` indexes the raw buffer; use this whenever the masked buffer
    /// is what gets drawn.
    pub fn get_masked_pos(&self) -> usize {
        self.prompt_mask
            .masked_index(self.cursor_pos, self.buffer.len())
    }

    fn submit(&mut self) -> String {
        // If we have no buffer then swap in the last buffer
        if self.last_command_enabled && self.buffer.is_empty() {
            mem::swap(&mut self.last_buffer, &mut self.buffer);
        }

        self.submitted = Some((self.get_buffer(), self.cursor_pos, self.prompt_mask.clone()));
        // Insert history
        let cmd = if !self.buffer.is_empty() {
            let command = self.get_buffer();
            self.completion_tree.insert(&command);
            command
        } else {
            String::new()
        };

        if self.last_command_enabled {
            // Clear the last buffer and swap them
            self.last_buffer.clear();
            mem::swap(&mut self.last_buffer, &mut self.buffer);
        } else {
            self.buffer.clear();
        }

        self.edited();
        self.cursor_pos = 0;

        cmd
    }

    pub(crate) fn step_left(&mut self) {
        if self.cursor_pos > 0 {
            self.cursor_pos -= 1;
        }
    }

    pub(crate) fn step_right(&mut self) {
        // Actualize the last buffer if the current is empty
        if self.buffer.is_empty() {
            mem::swap(&mut self.last_buffer, &mut self.buffer);
            self.cursor_pos = self.buffer.len();
        } else if self.cursor_pos < self.buffer.len() {
            self.cursor_pos += 1;
        }
    }

    fn move_to_start(&mut self) {
        self.cursor_pos = 0;
    }

    fn move_to_end(&mut self) {
        self.cursor_pos = self.buffer.len();
    }

    pub(crate) fn step_word_right(&mut self) {
        let origin = (self.cursor_pos + 1).min(self.buffer.len());
        self.cursor_pos = if let Some(pos) = self.buffer[origin..].iter().position(|c| *c == ' ') {
            origin + pos
        } else {
            self.buffer.len()
        }
    }

    pub(crate) fn step_word_left(&mut self) {
        let origin = self.cursor_pos.max(1) - 1;
        self.cursor_pos = if let Some(pos) = self.buffer[0..origin].iter().rposition(|c| *c == ' ')
        {
            pos + 1
        } else {
            0
        }
    }

    pub(crate) fn delete_to_end(&mut self) {
        self.buffer.drain(self.cursor_pos..self.buffer.len());
        self.edited();
    }

    pub(crate) fn delete_from_start(&mut self) {
        self.buffer.drain(0..self.cursor_pos);
        self.edited();
        self.cursor_pos = 0;
    }

    pub(crate) fn delete_right(&mut self) {
        if self.cursor_pos < self.buffer.len() {
            self.buffer.remove(self.cursor_pos);
            self.edited();
        }
    }

    pub(crate) fn delete_word_right(&mut self) {
        let origin = self.cursor_pos;
        self.step_word_right();
        if origin != self.cursor_pos {
            self.buffer.drain(origin..self.cursor_pos);
            self.edited();
            self.cursor_pos = origin;
        }
    }

    pub(crate) fn delete_word_left(&mut self) {
        let origin = self.cursor_pos;
        self.step_word_left();
        if origin != self.cursor_pos {
            self.buffer.drain(self.cursor_pos..origin);
            self.edited();
        }
    }

    pub(crate) fn remove(&mut self) -> Option<char> {
        if self.cursor_pos > 0 {
            let removed = if self.cursor_pos < self.buffer.len() {
                Some(self.buffer.remove(self.cursor_pos - 1))
            } else {
                self.buffer.pop()
            };
            self.edited();
            self.step_left();
            removed
        } else {
            None
        }
    }

    fn push_key(&mut self, c: char) {
        if self.cursor_pos >= self.buffer.len() {
            self.buffer.push(c);
        } else {
            self.buffer.insert(self.cursor_pos, c);
        }
        self.edited();
        self.step_right();
    }

    fn edited(&mut self) {
        self.clear_mask();
        self.completion.clear();
        self.selected_suggestion = None;
        self.suggestions_hidden = false;
        self.suggestions = None;
    }

    fn matches(&mut self, world: Option<&str>) -> Arc<[Suggestion]> {
        if self.buffer.is_empty() || self.cursor_pos != self.buffer.len() {
            return Arc::default();
        }
        if let Some(cached) = &self.suggestions {
            if cached.world.as_deref() == world {
                return cached.items.clone();
            }
        }
        let Some(script) = self.script.upgrade() else {
            return Arc::default();
        };
        let items: Arc<[Suggestion]> = script
            .lock()
            .unwrap()
            .suggestions(&self.get_buffer(), world)
            .into();
        self.selected_suggestion = None;
        self.suggestions = Some(Suggestions {
            world: world.map(str::to_owned),
            items: items.clone(),
        });
        items
    }

    pub(super) fn suggestions(&mut self, world: Option<&str>) -> Arc<[Suggestion]> {
        if self.suggestions_hidden
            || self.preview.is_some()
            || !self.completion.is_empty()
            || !self.prompt_mask.is_empty()
        {
            return Arc::default();
        }
        self.matches(world)
    }

    fn suggestion_key(&mut self, key: &str, world: Option<&str>) -> Option<Event> {
        if !self.popup_enabled {
            return None;
        }
        let items = self.suggestions(world);
        if items.is_empty() {
            return None;
        }
        let (index, accept) = self.script.upgrade()?.lock().unwrap().suggestion_key(
            world,
            key,
            self.selected_suggestion,
            items.len(),
        )?;
        if index == 0 {
            self.suggestions_hidden = true;
            self.selected_suggestion = None;
        } else {
            let item = items.get(index - 1)?;
            if accept {
                self.set(item.text.clone());
                self.suggestions_hidden = true;
                return Some(Event::UserInputBuffer(self.get_buffer(), self.get_pos()));
            }
            self.selected_suggestion = Some(index - 1);
            self.tts_ctrl.lock().unwrap().speak(&item.text, true);
        }
        Some(Event::RefreshInput)
    }

    fn mouse_event(
        &mut self,
        mouse: MouseEvent,
        session: &Session,
    ) -> anyhow::Result<Option<Event>> {
        let (x, y) = (mouse.column, mouse.row);
        if matches!(
            mouse.kind,
            MouseEventKind::Down(_) | MouseEventKind::Drag(_) | MouseEventKind::Up(_)
        ) {
            if !self.mouse.dividers.is_empty() && self.mouse.popup.is_none() {
                let mut manager = session.world_manager.lock().unwrap();
                let panes = &mut manager.panes;
                if matches!(mouse.kind, MouseEventKind::Down(_)) {
                    panes.drag = self
                        .mouse
                        .dividers
                        .iter()
                        .find(|d| d.area.contains((x, y).into()))
                        .cloned();
                    if panes.drag.is_some() {
                        self.pressed = None;
                        return Ok(None);
                    }
                } else if panes.drag.is_some() {
                    panes.move_divider(x, y);
                    if matches!(mouse.kind, MouseEventKind::Up(_)) {
                        panes.drag = None;
                    }
                    return Ok(Some(Event::RefreshInput));
                }
            }
            let selection = Event::MouseSelection(mouse);
            match mouse.kind {
                MouseEventKind::Down(_) => self.pressed = Some((x, y)),
                MouseEventKind::Drag(_) => self.pressed = None,
                MouseEventKind::Up(_) if self.pressed.take() == Some((x, y)) => {
                    session.main_writer.send(
                        session
                            .lua_script
                            .lock()
                            .unwrap()
                            .capture_display_event(selection),
                    )?;
                    return self.mouse_click_or_scroll(mouse, session);
                }
                _ => {}
            }
            return Ok(Some(selection));
        }
        self.mouse_click_or_scroll(mouse, session)
    }

    fn mouse_click_or_scroll(
        &mut self,
        mouse: MouseEvent,
        session: &Session,
    ) -> anyhow::Result<Option<Event>> {
        let (x, y) = (mouse.column, mouse.row);
        let wheel = match mouse.kind {
            MouseEventKind::ScrollUp => Some("up"),
            MouseEventKind::ScrollDown => Some("down"),
            _ => None,
        };
        let mut dismissed = None;
        if let Some(popup) = &self.mouse.popup {
            let inside = popup.area.contains((x, y).into());
            let index = popup.index(x, y);
            match &popup.kind {
                PopupKind::Picker(picker) => {
                    if !self.picker.as_ref().is_some_and(|p| Arc::ptr_eq(p, picker)) {
                        return Ok(None);
                    }
                    let action = match (wheel, index) {
                        (Some(direction), _) if inside => Input::Key(format!("wheel-{direction}")),
                        (None, Some(index)) => Input::PickerAction {
                            picker: picker.clone(),
                            index,
                            activate: true,
                        },
                        _ => return Ok(None),
                    };
                    let event = self.preview_key(&action, &session.lua_script);
                    handle_script_ui_io(self, &session.lua_script, &session.main_writer)?;
                    return Ok(event);
                }
                PopupKind::Suggestions(items) => {
                    if !self
                        .suggestions
                        .as_ref()
                        .is_some_and(|s| Arc::ptr_eq(&s.items, items))
                    {
                        return Ok(None);
                    }
                    let world = session.active_world_name();
                    if inside {
                        let key = match (wheel, index) {
                            (Some(direction), _) => direction,
                            (None, Some(index)) => {
                                self.selected_suggestion = Some(index);
                                "click"
                            }
                            _ => return Ok(None),
                        };
                        return Ok(self.suggestion_key(key, Some(&world)));
                    }
                    if wheel.is_none() {
                        dismissed = self.suggestion_key("outside", Some(&world));
                    }
                }
            }
        }
        if dismissed.is_none() && wheel.is_none() && self.mouse.popup.is_none() {
            if let Some((_, world, object)) = self
                .mouse
                .objects
                .iter()
                .find(|(r, _, _)| r.contains((x, y).into()))
            {
                return Ok(Some(Event::Inspect(world.clone(), object.clone())));
            }
        }
        if dismissed.is_none() && !self.mouse.dividers.is_empty() {
            let wm = session.world_manager.lock().unwrap();
            if let Some(view) = wm
                .panes
                .views
                .iter()
                .find(|v| v.name != wm.active_world && v.area.contains((x, y).into()))
            {
                let Some(direction) = wheel else {
                    return Ok(Some(Event::SwitchWorld(view.name.clone())));
                };
                if let Some(world) = wm.worlds.get(&view.name) {
                    let mut tabs = world.tab_set.lock().unwrap();
                    if let Some(history) = tabs.background_history() {
                        let max = super::widget::tail_start(
                            history,
                            world.display.show_tags,
                            view.area.width,
                            view.output(true).height,
                        );
                        let scroll = history
                            .saved_scroll
                            .get_or_insert_with(super::scroll_data::ScrollData::new);
                        let pos = if scroll.active { scroll.pos } else { max };
                        scroll.pos = if direction == "up" {
                            pos.saturating_sub(5)
                        } else {
                            (pos + 5).min(max)
                        };
                        scroll.active = scroll.pos < max;
                    }
                }
                return Ok(Some(Event::RefreshInput));
            }
        }
        if let Some(direction) = wheel {
            return Ok(Some(if direction == "up" {
                Event::ScrollUp
            } else {
                Event::ScrollDown
            }));
        }
        if self.preview.is_none()
            && self.prompt_mask.is_empty()
            && self.mouse.editor.contains((x, y).into())
        {
            let column = self.mouse.offset + usize::from(x - self.mouse.editor.x);
            let mut width = 0;
            self.cursor_pos = self
                .buffer
                .iter()
                .take_while(|&&ch| {
                    width += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
                    width <= column
                })
                .count();
            return Ok(Some(Event::UserInputCursor(self.cursor_pos)));
        }
        Ok(dismissed)
    }

    pub(crate) fn tab_complete(&mut self) {
        self.complete_in(None);
    }

    fn complete_in(&mut self, world: Option<&str>) {
        if self.buffer.is_empty() {
            // Actualize the last buffer if the current is empty
            mem::swap(&mut self.last_buffer, &mut self.buffer);
            self.cursor_pos = self.buffer.len();
        } else {
            // Otherwise attempt a tab-complete
            if self.completion.is_empty() {
                let mut completions = Completions::default();
                let strbuf = self.get_buffer();
                if let Some(script) = self.script.upgrade() {
                    let script = script.lock().unwrap();
                    let displayed = script.displayed_world();
                    let world = world.or(displayed.as_deref());
                    if self.buffer.len() > 1 {
                        completions.merge(script.tab_complete_in(&strbuf, world));
                    }
                    drop(script);
                    let mut suggestions: Vec<_> = self
                        .matches(world)
                        .iter()
                        .map(|item| item.text.clone())
                        .collect();
                    if let Some(index) = self.selected_suggestion.filter(|_| self.popup_enabled) {
                        suggestions.rotate_left(index);
                    }
                    completions.add_all(&mut suggestions);
                }
                if self.buffer.len() > 1 {
                    if let Some(mut options) = self.completion_tree.complete(&strbuf) {
                        completions.add_all(&mut options);
                    }
                }

                // Remove duplicates but preserve order of occurence
                let mut occurences: HashSet<&String> = HashSet::new();
                let completions = completions.iter().fold(vec![], |mut acc, word| {
                    if !occurences.contains(word) {
                        acc.push(word.clone());
                    }
                    occurences.insert(word);
                    acc
                });

                self.completion.set_options(&strbuf, completions);
            }
            if let Some(comp) = self.completion.next() {
                self.tts_ctrl.lock().unwrap().speak(comp, true);
                self.buffer = comp.chars().collect();
                self.clear_mask();
                self.cursor_pos = self.buffer.len();
            }
        }
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.edited();
        self.cursor_pos = self.buffer.len();
    }

    pub fn restore_submission(&mut self, text: &str) {
        if let Some((submitted, cursor, mask)) = self
            .submitted
            .take()
            .filter(|(submitted, _, _)| submitted == text)
        {
            self.set(submitted);
            self.cursor_pos = cursor.min(self.buffer.len());
            self.prompt_mask = mask;
        } else {
            self.set(text.into());
        }
    }
    pub fn set(&mut self, line: String) {
        self.cancel_preview();
        self.buffer = line.chars().collect();
        self.edited();
        self.cursor_pos = self.buffer.len();
    }

    pub fn set_pos(&mut self, pos: usize) {
        self.cursor_pos = pos.min(self.buffer.len());
    }

    pub fn set_mask(&mut self, mask: PromptMask) -> &PromptMask {
        self.prompt_mask += mask;
        &self.prompt_mask
    }

    pub fn clear_mask(&mut self) {
        self.prompt_mask.clear();
    }
}

fn check_command_binds(
    name: &str,
    buffer: &mut CommandBuffer,
    script: &Arc<Mutex<LuaScript>>,
    writer: &Sender<Event>,
) -> anyhow::Result<bool> {
    let ran = {
        let mut script = script.lock().unwrap();
        script.check_bindings(name)
            || match name {
                "pageup" => script.check_bindings("page up"),
                "pagedown" => script.check_bindings("page down"),
                _ => false,
            }
    };
    if ran {
        handle_script_ui_io(buffer, script, writer)?;
    }
    Ok(ran)
}

fn handle_script_ui_io(
    buffer: &mut CommandBuffer,
    script: &Arc<Mutex<LuaScript>>,
    writer: &Sender<Event>,
) -> anyhow::Result<()> {
    let events = script.lock().unwrap().get_ui_events();
    for event in events {
        let scroll = match event {
            UiEvent::ScrollDown => Event::ScrollDown,
            UiEvent::ScrollUp => Event::ScrollUp,
            UiEvent::ScrollTop => Event::ScrollTop,
            UiEvent::ScrollBottom => Event::ScrollBottom,
            _ => {
                buffer.apply_ui_event(event, None);
                continue;
            }
        };
        writer.send(script.lock().unwrap().capture_display_event(scroll))?;
    }
    let mut script = script.lock().unwrap();
    script.set_prompt_content(buffer.get_buffer(), buffer.get_pos());
    for line in script.get_output_lines() {
        writer.send(Event::Output(line))?;
    }
    Ok(())
}

fn edit_input(
    session: &Session,
    buffer: &mut CommandBuffer,
    mut input: Input,
) -> anyhow::Result<Option<Event>> {
    if let Input::Paste(s) = &mut input {
        if s.contains('\n')
            && buffer.preview.is_none()
            && buffer.picker.is_none()
            && session.lua_script.lock().unwrap().review_paste(s)
        {
            return Ok(Some(Event::RefreshInput));
        }
        if !buffer.picker.as_ref().is_some_and(|p| p.controls.is_some()) {
            *s = s.replace('\n', " ");
        }
    }
    let writer = &session.main_writer;
    let script = &session.lua_script;
    if let Input::Mouse(mouse) = input {
        return buffer.mouse_event(mouse, session);
    }
    if let Some(event) = buffer.preview_key(&input, script) {
        handle_script_ui_io(buffer, script, writer)?;
        return Ok(Some(event));
    }

    if let Input::Key(name) = &input {
        if let Some(event) = buffer.suggestion_key(name, Some(&session.active_world_name())) {
            return Ok(Some(event));
        }
    }

    let orig_pos = buffer.get_pos();
    let orig_len = buffer.buffer.len();
    let mut bound = false;
    match input {
        Input::Char(c) => {
            session.tts_ctrl.lock().unwrap().key_press(c);
            buffer.push_key(c);
            buffer.last_buffer.clear();
        }
        Input::Paste(text) => {
            let pos = buffer.get_pos();
            buffer.buffer.splice(pos..pos, text.chars());
            buffer.cursor_pos += text.chars().count();
            buffer.edited();
            buffer.last_buffer.clear();
        }
        Input::Key(name) if check_command_binds(&name, buffer, script, writer)? => bound = true,
        Input::Key(name) => match name.as_str() {
            "enter" | "ctrl-j" => {
                let mut line = Line::from(buffer.submit());
                line.flags.source = Some("user".into());
                let lua = script.lock().unwrap();
                writer.send(
                    lua.capture_display_event(Event::ServerInput(lua.displayed_world(), line)),
                )?;
            }
            "tab" => buffer.tab_complete(),
            "ctrl-l" => {
                writer.send(Event::Redraw)?;
                return Ok(None);
            }
            "ctrl-c" => {
                writer.send(Event::Quit(QuitMethod::CtrlC))?;
                return Ok(None);
            }
            "left" => buffer.step_left(),
            "right" => buffer.step_right(),
            "backspace" => {
                if let Some(c) = buffer.remove() {
                    session.tts_ctrl.lock().unwrap().key_press(c);
                }
                buffer.last_buffer.clear();
            }
            "delete" => buffer.delete_right(),
            _ => return Ok(None),
        },
        _ => unreachable!(),
    }

    if buffer.preview.is_some() {
        Ok(Some(Event::RefreshInput))
    } else if orig_len == buffer.buffer.len() && orig_pos != buffer.get_pos() {
        Ok(Some(Event::UserInputCursor(buffer.get_pos())))
    } else if !bound || orig_len != buffer.buffer.len() {
        let (text, pos) = buffer.display_input();
        Ok(Some(Event::UserInputBuffer(text, pos)))
    } else {
        Ok(None)
    }
}

pub(super) fn handle_input(session: &Session, input: Input) -> anyhow::Result<()> {
    let event = match input {
        Input::Resize => Event::Redraw,

        _ => {
            let mut buffer = session.command_buffer.lock().unwrap();
            buffer.sync_dialog(session);
            if let Input::PickerAction { picker, .. } = &input {
                if !buffer
                    .picker
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, picker))
                {
                    return Ok(());
                }
            }
            let Some(event) = edit_input(session, &mut buffer, input)? else {
                return Ok(());
            };
            let mut lua = session.lua_script.lock().unwrap();
            if !matches!(
                event,
                Event::RefreshInput
                    | Event::MouseSelection(_)
                    | Event::ScrollUp
                    | Event::ScrollDown
            ) {
                lua.set_prompt_mask_content(buffer.get_mask());
                lua.set_prompt_content(buffer.get_buffer(), buffer.get_pos());
            }
            lua.capture_display_event(event)
        }
    };
    session.main_writer.send(event)?;
    Ok(())
}

pub fn spawn_input_thread(session: Session) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("input-thread".into())
        .spawn(move || {
            debug!("Input stream spawned");
            loop {
                match crossterm::event::read() {
                    Ok(event) => {
                        if let Some(input) = Input::from_event(event) {
                            if handle_input(&session, input).is_err() {
                                break;
                            }
                        }
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(err) => {
                        let _ = session
                            .main_writer
                            .send(Event::Quit(QuitMethod::Error(format!(
                                "Terminal input failed: {err}"
                            ))));
                        break;
                    }
                }
            }
            debug!("Input stream closing");
        })
        .unwrap()
}

#[cfg(test)]
mod command_test {

    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};

    use super::Input;

    use super::check_command_binds;
    use super::CommandBuffer;
    use crate::lua::LuaScriptBuilder;
    use crate::tts::TTSController;
    use crate::Event;

    fn push_string(buffer: &mut CommandBuffer, msg: &str) {
        msg.chars().for_each(|c| buffer.push_key(c));
    }

    fn get_command() -> (CommandBuffer, Receiver<Event>) {
        let (tx, rx): (Sender<Event>, Receiver<Event>) = channel();
        let buffer = CommandBuffer::new(
            Arc::new(Mutex::new(TTSController::new(false, true))),
            Arc::new(Mutex::new(
                LuaScriptBuilder::new(tx).dimensions((100, 100)).build(),
            )),
            false,
        );
        (buffer, rx)
    }

    #[test]
    fn displayed_cursor_tracks_prompt_decorations() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "ab");
        buffer.step_left();
        let mut mask = super::PromptMask::new();
        mask.insert(0, "界".into());
        buffer.set_mask(mask);
        assert_eq!(buffer.display_input(), ("界ab".to_owned(), 2));
        assert_eq!(buffer.get_pos(), 1);
    }

    #[test]
    fn test_editing() {
        let mut buffer = get_command().0;

        push_string(&mut buffer, "test is test");
        assert_eq!(buffer.get_buffer(), "test is test");
        assert_eq!(buffer.get_pos(), 12);
        buffer.step_left();
        buffer.step_left();
        buffer.step_left();
        buffer.step_left();
        buffer.remove();
        buffer.remove();
        buffer.remove();
        buffer.remove();
        assert_eq!(buffer.get_buffer(), "testtest");
        assert_eq!(buffer.get_pos(), 4);
        push_string(&mut buffer, " confirm ");
        assert_eq!(buffer.get_buffer(), "test confirm test");
        assert_eq!(buffer.get_pos(), 13);
    }

    #[test]
    fn test_no_zero_index_remove_crash() {
        let mut buffer = get_command().0;
        buffer.push_key('t');
        buffer.step_left();
        assert_eq!(buffer.get_pos(), 0);
        buffer.remove();
        assert_eq!(buffer.get_pos(), 0);
    }

    #[test]
    fn test_input_navigation() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.step_word_left();
        assert_eq!(buffer.cursor_pos, 12);
        buffer.step_word_left();
        assert_eq!(buffer.cursor_pos, 5);
        buffer.step_word_left();
        assert_eq!(buffer.cursor_pos, 0);
        buffer.step_word_left();
        assert_eq!(buffer.cursor_pos, 0);
        buffer.step_word_right();
        assert_eq!(buffer.cursor_pos, 4);
        buffer.step_word_right();
        assert_eq!(buffer.cursor_pos, 11);
        buffer.step_word_right();
        assert_eq!(buffer.cursor_pos, 17);
        buffer.step_word_right();
        assert_eq!(buffer.cursor_pos, 17);
    }

    #[test]
    fn test_end_start_navigation() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.move_to_start();
        assert_eq!(buffer.cursor_pos, 0);
        buffer.move_to_start();
        assert_eq!(buffer.cursor_pos, 0);
        buffer.move_to_end();
        assert_eq!(buffer.cursor_pos, 17);
        buffer.move_to_end();
        assert_eq!(buffer.cursor_pos, 17);
    }

    #[test]
    fn test_delete_rest_of_line() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.move_to_start();
        buffer.step_word_right();
        buffer.delete_from_start();
        assert_eq!(buffer.get_buffer(), " random words");
    }

    #[test]
    fn test_delete_from_start_of_line() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.move_to_start();
        buffer.step_word_right();
        buffer.step_word_right();
        buffer.delete_to_end();
        assert_eq!(buffer.get_buffer(), "some random");
    }

    #[test]
    fn test_delete_right() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.move_to_start();
        buffer.step_word_right();
        buffer.delete_right();
        assert_eq!(buffer.get_buffer(), "somerandom words");
        buffer.delete_right();
        assert_eq!(buffer.get_buffer(), "someandom words");
        buffer.move_to_end();
        buffer.delete_right();
        assert_eq!(buffer.get_buffer(), "someandom words");
    }

    #[test]
    fn test_delete_word_left() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.move_to_end();
        buffer.delete_word_left();
        assert_eq!(buffer.get_buffer(), "some random ");
        buffer.move_to_start();
        buffer.step_word_right();
        buffer.delete_word_left();
        assert_eq!(buffer.get_buffer(), " random ");
    }

    #[test]
    fn test_delete_word_right() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "some random words");
        buffer.move_to_start();
        buffer.delete_word_right();
        assert_eq!(buffer.get_buffer(), " random words");
        buffer.delete_word_right();
        assert_eq!(buffer.get_buffer(), " words");
    }

    #[test]
    fn test_fancy_chars() {
        let mut buffer = get_command().0;
        let input = "some weird chars: ÅÖÄø æĸœ→ €ßðßª“";
        push_string(&mut buffer, input);
        assert_eq!(input.chars().count(), buffer.buffer.len());
        assert_ne!(input.len(), buffer.buffer.len());
        assert_eq!(buffer.get_buffer().len(), input.len());
    }

    #[test]
    fn paste_edits_the_foreground_draft_without_submitting() {
        let (tx, rx) = channel();
        let (timer, _) = channel();
        let session = crate::session::SessionBuilder::new()
            .main_writer(tx)
            .timer_writer(timer)
            .screen_dimensions((80, 24))
            .build();
        rx.try_iter().for_each(drop);
        {
            let mut draft = session.command_buffer.lock().unwrap();
            draft.set("ab".into());
            draft.set_pos(1);
        }
        super::handle_input(&session, Input::Paste("é\n界".into())).unwrap();
        let draft = session.command_buffer.lock().unwrap();
        assert_eq!(draft.get_buffer(), "aé 界b");
        assert_eq!(draft.get_pos(), 4);
        assert!(
            matches!(rx.try_recv().unwrap(), Event::Owned(_,_,_,event) if matches!(*event, Event::UserInputBuffer(_, 4)))
        );
        assert!(rx.try_recv().is_err());
    }

    fn suggestion_buffer() -> (CommandBuffer, Arc<Mutex<crate::lua::LuaScript>>) {
        let (tx, _rx) = channel();
        let script = Arc::new(Mutex::new(
            LuaScriptBuilder::new(tx).dimensions((80, 24)).build(),
        ));
        let buffer = CommandBuffer::new(
            Arc::new(Mutex::new(TTSController::new(false, true))),
            script.clone(),
            false,
        );
        (buffer, script)
    }

    #[test]
    fn lua_can_suggest_non_command_input() {
        let (mut buffer, script) = suggestion_buffer();
        script
            .lock()
            .unwrap()
            .eval("ui.suggest = function(input) return {input .. ' north'} end")
            .unwrap();
        buffer.set("go".into());
        assert_eq!(buffer.suggestions(None)[0].text, "go north");
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), "go north");
    }

    #[test]
    fn enter_only_completes_after_explicit_selection() {
        let (mut buffer, _script) = suggestion_buffer();
        buffer.popup_enabled = true;
        buffer.set("/wo".into());
        assert!(buffer.suggestion_key("enter", None).is_none());
        buffer.suggestion_key("up", None);
        assert!(matches!(buffer.suggestion_key("enter", None),
            Some(Event::UserInputBuffer(text, 11)) if text == "/listworlds"));
        assert_eq!(buffer.get_buffer(), "/listworlds");
        assert!(buffer.suggestion_key("enter", None).is_none());
        buffer.set("/con".into());
        buffer.suggestion_key("down", None);
        buffer.suggestion_key("up", None);
        buffer.suggestion_key("enter", None);
        assert_eq!(buffer.get_buffer(), "/connect");
    }

    #[test]
    fn suggestion_keys_leave_the_draft_alone_until_tab() {
        let (mut buffer, _script) = suggestion_buffer();
        buffer.set("/con".into());
        assert!(buffer.suggestion_key("down", None).is_none());
        buffer.popup_enabled = true;
        assert!(buffer.suggestion_key("down", None).is_some());
        assert_eq!(buffer.get_buffer(), "/con");
        assert_eq!(buffer.get_pos(), 4);
        assert_eq!(buffer.selected_suggestion, Some(1));
        assert!(buffer.suggestion_key("up", None).is_some());
        assert_eq!(buffer.selected_suggestion, Some(0));
        assert!(buffer.suggestion_key("up", None).is_some());
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), "/disconnect");
        assert!(buffer.suggestion_key("up", None).is_none());
        buffer.set("/con".into());
        assert!(buffer.suggestion_key("down", None).is_some());
        buffer.push_key('n');
        assert_eq!(buffer.selected_suggestion, None);
        assert!(buffer.suggestion_key("esc", None).is_some());
        assert!(buffer.suggestion_key("up", None).is_none());
        assert_eq!(buffer.get_buffer(), "/conn");
    }

    #[test]
    fn slash_suggestions_follow_the_draft_and_tab_cycles_matches() {
        let (mut buffer, _script) = suggestion_buffer();
        buffer.push_key('/');
        let suggestions = buffer.suggestions(None);
        assert!(suggestions.iter().any(|s| s.text == "/world"));
        assert!(suggestions.iter().any(|s| s.text == "/lua"));
        assert!(suggestions
            .windows(2)
            .all(|pair| pair[0].text < pair[1].text));
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), suggestions[0].text);
        assert!(buffer.suggestions(None).is_empty());

        buffer.set("/ep".into());
        let items = buffer.suggestions(None);
        assert_eq!(items[0].text, "/help");
        assert_eq!(items[0].highlights, [3, 5]);
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), "/help");

        buffer.set("/con".into());
        let items = buffer.suggestions(None);
        assert_eq!(items[0].text, "/connect");
        assert_eq!(items[1].text, "/console");
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), "/connect");
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), "/console");
        buffer.remove();
        assert_eq!(buffer.suggestions(None)[0].text, "/console");
        buffer.tab_complete();
        assert_eq!(buffer.get_buffer(), "/console");
        buffer.push_key(' ');
        assert!(buffer.suggestions(None).is_empty());
    }

    #[test]
    fn slash_suggestions_only_appear_at_the_end_of_a_command_name() {
        let (mut buffer, _script) = suggestion_buffer();
        for text in ["", "say /con", "/world /con", "/nonexistent", "/connect"] {
            buffer.set(text.into());
            assert!(buffer.suggestions(None).is_empty());
        }
        buffer.set("/con".into());
        buffer.step_left();
        assert!(buffer.suggestions(None).is_empty());
        buffer.step_right();
        buffer.preview = Some(("/".into(), 1));
        assert!(buffer.suggestions(None).is_empty());
    }

    #[test]
    fn test_completions() {
        let mut buffer = get_command().0;
        push_string(&mut buffer, "batman");
        buffer.submit();
        push_string(&mut buffer, "bat");
        buffer.tab_complete();
        assert_eq!(buffer.completion.options, vec!["batman".to_string()]);
    }

    #[test]
    fn test_completion_with_big_chars() {
        // Issue #522
        let mut buffer = get_command().0;
        push_string(&mut buffer, "fend");
        buffer.completion.options = vec!["fender🎸".to_string()];
        buffer.tab_complete();
        assert_eq!(buffer.completion.options, vec!["fender🎸".to_string()]);
        assert_eq!(buffer.buffer, vec!['f', 'e', 'n', 'd', 'e', 'r', '🎸']);
        assert_eq!(buffer.cursor_pos, 7);
    }

    #[test]
    fn test_pos_cursor() {
        let mut buffer = get_command().0;
        let input = "Gibson Les Paul";
        push_string(&mut buffer, input);
        assert_eq!(buffer.get_pos(), input.len());
        buffer.set_pos(1000);
        assert_eq!(buffer.get_pos(), input.len());
        buffer.set_pos(0);
        assert_eq!(buffer.get_pos(), 0);
        buffer.set_pos(2);
        assert_eq!(buffer.get_pos(), 2);
        buffer.clear();
        assert_eq!(buffer.get_pos(), 0);
        push_string(&mut buffer, input);
        assert_eq!(buffer.get_pos(), input.len());
    }

    #[test]
    fn test_lua_key_binds() {
        let tts = Arc::new(Mutex::new(TTSController::new(false, false)));

        let (tx, _rx): (Sender<Event>, Receiver<Event>) = channel();
        let script = Arc::new(Mutex::new(
            LuaScriptBuilder::new(tx.clone())
                .dimensions((100, 100))
                .build(),
        ));
        let mut buffer = CommandBuffer::new(tts, script.clone(), false);

        for name in [
            "alt-b",
            "alt-f",
            "alt-d",
            "alt-backspace",
            "ctrl-a",
            "ctrl-b",
            "ctrl-e",
            "ctrl-f",
            "ctrl-d",
            "ctrl-h",
            "ctrl-k",
            "ctrl-u",
            "home",
            "end",
            "pageup",
            "pagedown",
            "ctrl-pageup",
            "ctrl-pagedown",
        ] {
            assert!(
                check_command_binds(name, &mut buffer, &script, &tx).unwrap(),
                "{name}"
            );
        }
    }

    fn get_command_with_last() -> (CommandBuffer, Receiver<Event>) {
        let (tx, rx): (Sender<Event>, Receiver<Event>) = channel();
        let buffer = CommandBuffer::new(
            Arc::new(Mutex::new(TTSController::new(false, true))),
            Arc::new(Mutex::new(
                LuaScriptBuilder::new(tx).dimensions((100, 100)).build(),
            )),
            true,
        );
        (buffer, rx)
    }

    #[test]
    fn test_last_command_stored_after_submit() {
        let mut buffer = get_command_with_last().0;
        push_string(&mut buffer, "hello");
        buffer.submit();
        // buffer should be empty, last_buffer should hold the command
        assert!(buffer.buffer.is_empty());
        assert_eq!(buffer.last_buffer.iter().collect::<String>(), "hello");
    }

    #[test]
    fn test_last_command_replayed_on_empty_submit() {
        let mut buffer = get_command_with_last().0;
        push_string(&mut buffer, "hello");
        buffer.submit();
        // submit again with empty buffer — should replay last command
        let replayed = buffer.submit();
        assert_eq!(replayed, "hello");
    }

    #[test]
    fn test_last_command_updates_on_new_submit() {
        let mut buffer = get_command_with_last().0;
        push_string(&mut buffer, "first");
        buffer.submit();
        push_string(&mut buffer, "second");
        buffer.submit();
        assert_eq!(buffer.last_buffer.iter().collect::<String>(), "second");
    }

    #[test]
    fn test_last_command_disabled_clears_last_buffer() {
        let mut buffer = get_command_with_last().0;
        push_string(&mut buffer, "hello");
        buffer.submit();
        assert!(!buffer.last_buffer.is_empty());
        buffer.enable_last_command(false);
        assert!(buffer.last_buffer.is_empty());
        assert!(!buffer.last_command_enabled);
    }

    #[test]
    fn test_last_command_enabled_sets_flag() {
        let mut buffer = get_command().0;
        assert!(!buffer.last_command_enabled);
        buffer.enable_last_command(true);
        assert!(buffer.last_command_enabled);
    }

    #[test]
    fn test_step_right_expands_last_command() {
        let mut buffer = get_command_with_last().0;
        push_string(&mut buffer, "hello");
        buffer.submit();
        assert!(buffer.buffer.is_empty());
        // step_right on empty buffer should swap in last_buffer
        buffer.step_right();
        assert_eq!(buffer.get_buffer(), "hello");
        assert_eq!(buffer.cursor_pos, "hello".len());
    }

    #[test]
    fn test_last_command_mask_covers_full_buffer() {
        let mut buffer = get_command_with_last().0;
        push_string(&mut buffer, "hello");
        buffer.submit();
        let mask = buffer.get_last_command_mask();
        // mask should have entries at 0 (open) and len of last_buffer (close)
        assert!(mask.contains_key(&0));
        assert!(mask.contains_key(&(buffer.last_buffer.len() as i32)));
    }

    #[test]
    fn test_last_command_not_stored_when_disabled() {
        let mut buffer = get_command().0; // last_command_enabled = false
        push_string(&mut buffer, "hello");
        buffer.submit();
        assert!(buffer.last_buffer.is_empty());
        assert!(buffer.buffer.is_empty());
    }

    #[test]
    fn test_last_command_empty_submit_when_disabled() {
        let mut buffer = get_command().0; // last_command_enabled = false
        push_string(&mut buffer, "hello");
        buffer.submit();
        // empty submit should return empty string, not replay last
        let result = buffer.submit();
        assert_eq!(result, String::new());
    }
}
