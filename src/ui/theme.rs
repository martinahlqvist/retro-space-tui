//! Green phosphor, with white for live values and yellow for reference points.
//!
//! Everything is drawn in these colors. `tint` then replaces them if another scheme is chosen.

use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier, Style},
};

use crate::app::{Level, Scheme};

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

/// The colors that differ between the schemes. Orange and red mean the same in all of them.
const PHOSPHOR: [Color; 7] = [BLACK, FAINT, DIM, GREEN, BRIGHT, WHITE, YELLOW];
const BLUE_PHOSPHOR: [Color; 7] = [
    Color::Rgb(4, 9, 14),
    Color::Rgb(20, 50, 72),
    Color::Rgb(44, 104, 146),
    Color::Rgb(104, 190, 240),
    Color::Rgb(176, 224, 255),
    Color::Rgb(238, 249, 255),
    YELLOW,
];
/// Yellow is lighter here, to stand out from the amber.
const AMBER_PHOSPHOR: [Color; 7] = [
    Color::Rgb(13, 9, 3),
    Color::Rgb(66, 46, 14),
    Color::Rgb(134, 94, 26),
    Color::Rgb(212, 150, 36),
    Color::Rgb(255, 206, 120),
    Color::Rgb(255, 250, 236),
    Color::Rgb(255, 242, 92),
];

/// Changes a finished screen to the colors of the scheme.
pub fn tint(buf: &mut Buffer, scheme: Scheme) {
    let colors = match scheme {
        Scheme::Green => return,
        Scheme::Blue => BLUE_PHOSPHOR,
        Scheme::Amber => AMBER_PHOSPHOR,
    };
    let replace = |color: &mut Color| {
        if let Some(i) = PHOSPHOR.iter().position(|c| c == color) {
            *color = colors[i];
        }
    };
    for cell in &mut buf.content {
        replace(&mut cell.fg);
        replace(&mut cell.bg);
    }
}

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
