use std::{
    io::{stdout, Write},
    sync::{Arc, Mutex},
};

use crate::{
    io::SaveData,
    model::{Settings, MOUSE_ENABLED, READER_MODE},
    session::Session,
    tts::TTSController,
};

use super::Terminal;
use super::{HeadlessScreen, History, ReaderScreen, SplitScreen, UserInterface};
use anyhow::Result;

pub struct UiWrapper {
    screen: Box<dyn UserInterface>,
    tts_ctrl: Arc<Mutex<TTSController>>,
}

impl UiWrapper {
    fn create_screen(
        writer: Box<dyn Write>,
        history: History,
        settings: &Settings,
    ) -> Result<Box<dyn UserInterface>> {
        let reader_mode = settings.get(READER_MODE)?;
        Terminal::mouse_capture(!reader_mode && settings.get(MOUSE_ENABLED)?)?;
        Ok(if reader_mode {
            Box::new(ReaderScreen::new(writer, history)?)
        } else if settings.get(crate::model::WIDGET_MODE)? {
            Box::new(super::widget::WidgetScreen::new(writer, history, settings)?)
        } else {
            Box::new(SplitScreen::new(writer, history)?)
        })
    }

    pub fn new(session: &Session) -> Result<Self> {
        let settings = Settings::try_load()?;
        let history = session
            .active_world_tab_set()
            .lock()
            .unwrap()
            .take_active_history();
        let screen = Self::create_screen(Box::new(stdout()), history, &settings)?;
        Ok(Self {
            screen,
            tts_ctrl: session.tts_ctrl.clone(),
        })
    }

    pub(crate) fn apply_world_display(
        screen: &mut dyn UserInterface,
        session: &Session,
    ) -> Result<crate::model::Line> {
        let worlds = session.world_manager.lock().unwrap();
        let world = worlds.get_active_world();
        let connection = world.connection.lock().unwrap();
        let host = connection.host.clone();
        let port = connection.port;
        drop(connection);
        let tabs = world.tab_set.lock().unwrap().list();
        let display = world.display.clone();
        let status = world.status_lines.clone();
        let top = world.top_area.clone();
        let tags = world.tags.clone();
        let prompt = world.prompt.clone();
        drop(worlds);
        screen.set_status_area_height(display.status_height)?;
        screen.swap_status_lines(status)?;
        screen.replace_top_area(top)?;
        screen.set_show_tags(display.show_tags)?;
        screen.set_tag_mask(display.tag_mask);
        screen.set_history_capacity(display.history_capacity);
        screen.clear_tags()?;
        for tag in &tags {
            screen.add_tag(tag)?;
        }
        screen.set_host(&host, port)?;
        screen.set_tab_indicator(tabs)?;
        Ok(prompt)
    }

    pub fn new_from(screen: Box<dyn UserInterface>, session: &Session) -> Result<Self> {
        let (writer, history) = screen.destroy()?;
        let settings = Settings::try_load()?;
        let reader_mode = settings.get(READER_MODE)?;
        let mut screen = Self::create_screen(writer, history, &settings)?;
        screen.setup()?;
        let prompt = Self::apply_world_display(screen.as_mut(), session)?;
        if !reader_mode {
            screen.print_prompt(&prompt);
        }
        let buffer = session.command_buffer.lock().unwrap();
        let (text, pos) = buffer.display_input();
        screen.print_prompt_input(&text, pos);
        Ok(Self {
            screen,
            tts_ctrl: session.tts_ctrl.clone(),
        })
    }

    pub fn headless(session: &Session) -> Result<Self> {
        Ok(Self {
            screen: Box::new(HeadlessScreen::new(
                session
                    .active_world_tab_set()
                    .lock()
                    .unwrap()
                    .take_active_history(),
            )),
            tts_ctrl: session.tts_ctrl.clone(),
        })
    }
}

impl UserInterface for UiWrapper {
    fn setup(&mut self) -> Result<()> {
        self.screen.setup()
    }

    fn print_error(&mut self, output: &str) {
        self.tts_ctrl.lock().unwrap().speak_error(output);
        self.screen.print_error(output);
    }

    fn print_info(&mut self, output: &str) {
        self.tts_ctrl.lock().unwrap().speak_info(output);
        self.screen.print_info(output);
    }

    fn print_output(&mut self, line: &crate::model::Line) {
        self.tts_ctrl.lock().unwrap().speak_line(line);
        self.screen.print_output(line);
    }

    fn print_prompt(&mut self, prompt: &crate::model::Line) {
        self.tts_ctrl.lock().unwrap().speak_line(prompt);
        self.screen.print_prompt(prompt);
    }

    fn print_prompt_input(&mut self, input: &str, pos: usize) {
        self.screen.print_prompt_input(input, pos);
    }

    fn print_send(&mut self, send: &crate::model::Line) {
        if let Some(line) = send.print_line() {
            self.tts_ctrl.lock().unwrap().speak_input(line);
        }
        self.screen.print_send(send);
    }

    fn reset(&mut self) -> Result<()> {
        self.screen.reset()
    }

    fn reset_scroll(&mut self) -> Result<()> {
        self.screen.reset_scroll()
    }

    fn clear_output_area(&mut self) -> Result<()> {
        self.screen.clear_output_area()
    }

    fn scroll_down(&mut self) -> Result<()> {
        self.screen.scroll_down()
    }

    fn scroll_lock(&mut self, lock: bool) -> Result<()> {
        self.screen.scroll_lock(lock)
    }

    fn scroll_to(&mut self, row: usize) -> Result<()> {
        self.screen.scroll_to(row)
    }

    fn scroll_top(&mut self) -> Result<()> {
        self.screen.scroll_top()
    }

    fn scroll_up(&mut self) -> Result<()> {
        self.screen.scroll_up()
    }

    fn find_up(&mut self, pattern: &crate::model::Regex) -> Result<()> {
        self.screen.find_up(pattern)
    }

    fn find_down(&mut self, pattern: &crate::model::Regex) -> Result<()> {
        self.screen.find_down(pattern)
    }

    fn set_host(&mut self, host: &str, port: u16) -> Result<()> {
        self.screen.set_host(host, port)
    }

    fn add_tag(&mut self, proto: &str) -> Result<()> {
        self.screen.add_tag(proto)
    }

    fn remove_tag(&mut self, proto: &str) -> Result<()> {
        self.screen.remove_tag(proto)
    }

    fn clear_tags(&mut self) -> Result<()> {
        self.screen.clear_tags()
    }

    fn set_status_area_height(&mut self, height: u16) -> Result<()> {
        self.screen.set_status_area_height(height)
    }

    fn set_show_tags(&mut self, show: bool) -> Result<()> {
        self.screen.set_show_tags(show)
    }

    fn set_tag_mask(&mut self, mask: crate::model::TagMask) {
        self.screen.set_tag_mask(mask);
    }

    fn set_history_capacity(&mut self, capacity: usize) {
        self.screen.set_history_capacity(capacity);
    }

    fn set_status_line(&mut self, line: usize, info: String) -> Result<()> {
        self.screen.set_status_line(line, info)
    }

    fn swap_status_lines(
        &mut self,
        status_lines: Vec<Option<String>>,
    ) -> Result<Vec<Option<String>>> {
        self.screen.swap_status_lines(status_lines)
    }

    fn set_top_line(&mut self, info: Option<String>) -> Result<()> {
        self.screen.set_top_line(info)
    }

    fn set_world_indicator(&mut self, text: String) -> Result<()> {
        self.screen.set_world_indicator(text)
    }
    fn replace_top_area(&mut self, area: super::top_area::TopArea) -> Result<()> {
        self.screen.replace_top_area(area)
    }

    fn set_top_row(
        &mut self,
        selector: super::TopRowSelector,
        opts: super::TopRowOpts,
    ) -> Result<()> {
        self.screen.set_top_row(selector, opts)
    }

    fn reset_top_row(&mut self, selector: super::TopRowSelector) -> Result<()> {
        self.screen.reset_top_row(selector)
    }

    fn add_top_row(&mut self, opts: super::TopRowOpts) -> Result<()> {
        self.screen.add_top_row(opts)
    }

    fn remove_top_row(&mut self, selector: super::TopRowSelector) -> Result<()> {
        self.screen.remove_top_row(selector)
    }

    fn prepare_frame(&mut self, session: &Session) {
        self.screen.prepare_frame(session);
    }
    fn refresh(&mut self, session: &Session) -> Result<()> {
        self.screen.refresh(session)
    }
    fn wake_after(&self) -> Option<std::time::Duration> {
        self.screen.wake_after()
    }
    fn tick(&mut self, session: &Session) -> Result<()> {
        self.screen.tick(session)
    }

    fn flush(&mut self) {
        self.screen.flush();
    }

    fn width(&self) -> u16 {
        self.screen.width()
    }

    fn height(&self) -> u16 {
        self.screen.height()
    }

    fn destroy(self: Box<Self>) -> Result<(Box<dyn Write>, History)> {
        self.screen.destroy()
    }

    fn restore_world(
        &mut self,
        name: &str,
        history: History,
        prompt: &crate::model::Line,
        unread_prompt: bool,
    ) -> Result<()> {
        if unread_prompt {
            self.tts_ctrl.lock().unwrap().speak_line(prompt);
        }
        self.screen
            .restore_world(name, history, prompt, unread_prompt)
    }

    fn swap_history(&mut self, new: History) -> Result<History> {
        self.screen.swap_history(new)
    }

    fn set_tab_indicator(&mut self, tabs: Vec<crate::tabs::TabInfo>) -> Result<()> {
        self.screen.set_tab_indicator(tabs)
    }
}
