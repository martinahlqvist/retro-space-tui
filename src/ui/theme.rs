//! Green phosphor, with white for live values and yellow for reference points.

use ratatui::style::{Color, Modifier, Style};

use crate::app::Level;

/// The background everywhere, black with a hint of green.
pub const BLACK: Color = Color::Rgb(4, 12, 7);
pub const FAINT: Color = Color::Rgb(20, 62, 35);
pub const DIM: Color = Color::Rgb(38, 122, 66);
pub const GREEN: Color = Color::Rgb(64, 212, 112);
pub const BRIGHT: Color = Color::Rgb(152, 255, 180);
pub const WHITE: Color = Color::Rgb(238, 255, 243);
pub const YELLOW: Color = Color::Rgb(255, 212, 84);
/// Between caution and warning on the temperature scale.
pub const ORANGE: Color = Color::Rgb(255, 146, 56);
pub const RED: Color = Color::Rgb(255, 92, 70);
/// The line in all graphs. Any color works here, such as `Color::Rgb(74, 144, 217)` for blue.
pub const GRAPH: Color = GREEN;
/// The background behind graphs, radar, process list and log. Set it to `BLACK` for the same as everywhere else.
pub const SCREEN: Color = Color::Rgb(0, 0, 0);

pub fn fg(color: Color) -> Style {
    Style::new().fg(color)
}

pub fn value() -> Style {
    fg(WHITE).add_modifier(Modifier::BOLD)
}

/// Black text on a lit block.
pub fn block(color: Color) -> Style {
    Style::new()
        .fg(BLACK)
        .bg(color)
        .add_modifier(Modifier::BOLD)
}

pub fn level(level: Level) -> Color {
    match level {
        Level::Normal => GREEN,
        Level::Caution => YELLOW,
        Level::Warning => RED,
    }
}
