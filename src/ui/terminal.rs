use crossterm::{
    cursor::Show,
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    style::ResetColor,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, stdout, Write};

pub(crate) struct Terminal;

impl Terminal {
    pub fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(guard)
    }

    pub fn mouse_capture(enabled: bool) -> io::Result<()> {
        if enabled {
            execute!(stdout(), EnableMouseCapture)
        } else {
            execute!(stdout(), DisableMouseCapture)
        }
    }

    pub fn restore() {
        if terminal::is_raw_mode_enabled().unwrap_or(false) {
            let mut out = stdout();
            let _ = write!(out, "{}", super::ResetScrollRegion);
            let _ = execute!(
                out,
                DisableMouseCapture,
                DisableBracketedPaste,
                ResetColor,
                Show,
                LeaveAlternateScreen
            );
            let _ = terminal::disable_raw_mode();
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        Self::restore();
    }
}
