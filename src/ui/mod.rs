pub use self::{
    ansi::*,
    command::spawn_input_thread,
    command::CommandBuffer,
    headless_screen::HeadlessScreen,
    help_handler::HelpHandler,
    history::History,
    reader_screen::ReaderScreen,
    split_screen::SplitScreen,
    top_area::{TopPrefix, TopPrefixStyle, TopRowBody, TopRowOpts, TopRowSelector},
    ui_wrapper::UiWrapper,
    user_interface::{wrap_line, UserInterface},
};

#[cfg(test)]
pub use self::user_interface::MockUserInterface;

mod ansi;
mod command;
mod headless_screen;
mod help_handler;
pub(crate) use help_handler::HelpIndex;
pub(crate) mod history;
mod input;
mod input_layout;
mod layout;
mod reader_screen;
pub(crate) mod scroll_data;
mod split_screen;
mod terminal;
pub(crate) use terminal::Terminal;
pub(crate) mod top_area;
mod ui_wrapper;
mod user_interface;

pub(crate) mod panes;
pub(crate) mod status;
pub(crate) mod widget;
