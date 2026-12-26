use crossterm::cursor::MoveTo;
use std::fmt;

pub(super) fn move_to(column: u16, row: u16) -> MoveTo {
    MoveTo(column.saturating_sub(1), row.saturating_sub(1))
}

pub struct ScrollRegion(pub u16, pub u16);
impl fmt::Display for ScrollRegion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\x1b[{};{}r", self.0, self.1)
    }
}

pub struct ResetScrollRegion;
impl fmt::Display for ResetScrollRegion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\x1b[r")
    }
}

pub struct DisableOriginMode;
impl fmt::Display for DisableOriginMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\x1b[?6l")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_coordinates_are_one_based() {
        assert_eq!(move_to(1, 1).to_string(), "\x1b[1;1H");
        assert_eq!(move_to(80, 24).to_string(), "\x1b[24;80H");
        assert_eq!(move_to(0, 0), move_to(1, 1));
    }

    #[test]
    fn test_scroll_region_display() {
        let region = ScrollRegion(5, 20);
        assert_eq!(format!("{}", region), "\x1b[5;20r");
    }

    #[test]
    fn test_scroll_region_display_different_values() {
        let region = ScrollRegion(1, 100);
        assert_eq!(format!("{}", region), "\x1b[1;100r");
    }

    #[test]
    fn test_reset_scroll_region_display() {
        let reset = ResetScrollRegion;
        assert_eq!(format!("{}", reset), "\x1b[r");
    }

    #[test]
    fn test_disable_origin_mode_display() {
        let disable = DisableOriginMode;
        assert_eq!(format!("{}", disable), "\x1b[?6l");
    }
}
