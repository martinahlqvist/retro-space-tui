//! Drawing primitives. All of them clip, so callers need not check that text fits.

use std::collections::VecDeque;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

use super::theme::*;

/// Writes at an offset inside `area` and returns the offset after the text.
pub fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, style: Style) -> u16 {
    if x >= area.width || y >= area.height {
        return x;
    }
    let (end, _) = buf.set_stringn(
        area.x + x,
        area.y + y,
        text,
        (area.width - x) as usize,
        style,
    );
    end - area.x
}

/// Writes against the right edge, or nothing at all if it would reach left of `min`.
pub fn put_right(buf: &mut Buffer, area: Rect, min: u16, y: u16, text: &str, style: Style) {
    let len = text.chars().count() as u16;
    if min + len <= area.width {
        put(buf, area, area.width - len, y, text, style);
    }
}

/// The text, or its beginning and an ellipsis if it does not fit from `x` in `width`.
pub fn cut(text: &str, width: u16, x: u16) -> String {
    let room = usize::from(width.saturating_sub(x));
    if text.chars().count() <= room {
        return text.to_owned();
    }
    let mut short: String = text.chars().take(room.saturating_sub(1)).collect();
    short.push('…');
    short
}

/// Hands out rows from the top or bottom of a panel until there are none left.
pub struct Rows(pub Rect);

impl Rows {
    pub fn left(&self) -> u16 {
        self.0.height
    }

    pub fn top(&mut self, n: u16) -> Rect {
        let n = n.min(self.0.height);
        let rows = Rect {
            height: n,
            ..self.0
        };
        self.0.y += n;
        self.0.height -= n;
        rows
    }

    pub fn bottom(&mut self, n: u16) -> Rect {
        let n = n.min(self.0.height);
        self.0.height -= n;
        Rect {
            y: self.0.bottom(),
            height: n,
            ..self.0
        }
    }
}

pub struct Frame<'a> {
    pub number: usize,
    pub title: &'a str,
    pub model: &'a str,
    pub color: Color,
    pub lamp: Color,
    /// Readings for the lower edge. The frame then has solid bars above and below.
    pub foot: Option<&'a str>,
}

impl Frame<'_> {
    /// Draws the frame and returns the area inside it, with one column of air on each side.
    pub fn draw(&self, buf: &mut Buffer, area: Rect) -> Rect {
        let (w, h) = (area.width, area.height);
        if w < 4 || h < 2 {
            return Rect { height: 0, ..area };
        }
        let edge = if self.color == GREEN { DIM } else { self.color };
        let line = fg(edge);
        // Text on a solid bar, which is dark green or the color of an alarm.
        let on_bar = |color| {
            let color = if edge == DIM { color } else { BLACK };
            fg(color).bg(edge)
        };
        let solid = self.foot.is_some();
        let bar = "─".repeat(w as usize);
        for y in [0, h - 1] {
            if solid {
                put(buf, area, 0, y, &" ".repeat(w as usize), on_bar(WHITE));
            } else {
                put(buf, area, 0, y, &bar, line);
            }
        }
        for y in 1..h - 1 {
            put(buf, area, 0, y, "│", line);
            put(buf, area, w - 1, y, "│", line);
        }
        let corner = fg(if self.color == GREEN {
            BRIGHT
        } else {
            self.color
        });
        for (x, y, c) in [
            (0, 0, "┏━"),
            (w - 2, 0, "━┓"),
            (0, h - 1, "┗━"),
            (w - 2, h - 1, "━┛"),
        ] {
            if !solid {
                put(buf, area, x, y, c, corner);
            }
        }
        let head = Rect {
            x: area.x + 2,
            width: w - 4,
            height: 1,
            ..area
        };
        let text = |color| if solid { on_bar(color) } else { fg(color) };
        let number = format!(" {} ", self.number);
        let x = put(buf, head, 0, 0, &number, text(YELLOW));
        let x = put(
            buf,
            head,
            x,
            0,
            &format!(" {} ", self.title),
            block(self.color),
        );
        // The lamp keeps its three cells, a long model name is cut before it.
        let name = Rect {
            width: head.width.saturating_sub(4),
            ..head
        };
        // Too long a name loses its first words (the maker), never the end of the model number.
        let room = usize::from(name.width.saturating_sub(x + 2));
        let mut model = self.model;
        while model.chars().count() > room {
            model = model.split_once(' ').map_or("", |(_, rest)| rest);
        }
        if !model.is_empty() {
            put(buf, name, x, 0, &format!(" {model} "), text(WHITE));
        }
        put_right(buf, head, x, 0, " ■ ", fg(self.lamp));
        if let Some(foot) = self.foot {
            let row = Rect {
                y: area.y + h - 1,
                ..head
            };
            let x = put(buf, row, 1, 0, foot, text(WHITE));
            put_right(buf, row, x + 2, 0, "1 MARK = 1 S ", text(BRIGHT));
        }
        Rect::new(area.x + 2, area.y + 1, w - 4, h - 2)
    }
}

/// One line: label, bar, value. `ratio` is 0 to 1.
pub fn gauge(buf: &mut Buffer, row: Rect, label: &str, ratio: f64, value_text: &str, color: Color) {
    let text = value_text.chars().count().max(6) as u16;
    put(buf, row, 0, 0, label, fg(GREEN));
    put_right(buf, row, 6, 0, value_text, value());
    let bar = Rect {
        x: row.x + 6.min(row.width),
        width: row.width.saturating_sub(6 + text + 1),
        ..row
    };
    meter(buf, bar, ratio, color);
}

/// A segmented bar. The outermost lit segment is white.
pub fn meter(buf: &mut Buffer, bar: Rect, ratio: f64, color: Color) {
    let lit = (ratio.clamp(0.0, 1.0) * f64::from(bar.width)).round() as u16;
    for x in 0..bar.width {
        let (segment, style) = if x + 1 == lit {
            ("▮", fg(WHITE))
        } else if x < lit {
            ("▮", fg(color))
        } else {
            ("▯", fg(FAINT))
        };
        put(buf, bar, x, 0, segment, style);
    }
}

/// Labels and values in as many columns as fit.
pub fn facts(buf: &mut Buffer, area: Rect, facts: &[(&str, String)]) {
    let columns = fact_columns(area.width);
    let cells = split_columns(area, columns);
    for (i, (label, text)) in facts.iter().enumerate() {
        let i = i as u16;
        let y = i / columns;
        if y >= area.height {
            break;
        }
        let cell = Rect {
            y: area.y + y,
            height: 1,
            ..cells[usize::from(i % columns)]
        };
        let x = put(buf, cell, 0, 0, label, fg(DIM));
        put_right(buf, cell, x + 1, 0, text, fg(WHITE));
        let dots = cell
            .width
            .saturating_sub(x + text.chars().count() as u16 + 2);
        put(buf, cell, x + 1, 0, &"·".repeat(dots as usize), fg(FAINT));
    }
}

fn fact_columns(width: u16) -> u16 {
    ((width + 2) / 25).clamp(1, 3)
}

/// Equal columns two cells apart. The last one ends at the right edge.
pub fn split_columns(area: Rect, columns: u16) -> Vec<Rect> {
    let width = (area.width + 2) / columns;
    (0..columns)
        .map(|i| {
            let x = area.x + i * width;
            Rect {
                x,
                width: if i + 1 == columns {
                    area.right().saturating_sub(x)
                } else {
                    width.saturating_sub(2)
                },
                ..area
            }
        })
        .collect()
}

pub fn fact_rows(width: u16, count: usize) -> u16 {
    (count as u16).div_ceil(fact_columns(width))
}

/// A caption above a line graph, newest sample to the right.
pub fn graph(
    buf: &mut Buffer,
    area: Rect,
    caption: &str,
    note: &str,
    data: &VecDeque<f64>,
    max: f64,
) {
    let mut rows = Rows(area);
    if rows.left() >= 3 {
        let row = rows.top(1);
        let x = put(buf, row, 0, 0, caption, fg(DIM));
        put_right(buf, row, x + 1, 0, note, fg(YELLOW));
    }
    let area = rows.0;
    if area.is_empty() {
        return;
    }
    buf.set_style(area, Style::new().bg(SCREEN));
    // Braille dots of a cell, bottom to top, left and right half.
    const DOTS: [[u32; 4]; 2] = [[0x40, 0x04, 0x02, 0x01], [0x80, 0x20, 0x10, 0x08]];
    let levels = usize::from(area.height) * 4;
    // Height of a sample in dots from 1, counted back from the newest.
    let height = |back: usize| -> Option<usize> {
        let ratio = data[data.len().checked_sub(back + 1)?] / max.max(f64::MIN_POSITIVE);
        Some(((ratio.clamp(0.0, 1.0) * levels as f64).round() as usize).max(1))
    };
    // The dots a sample lights: its own, and those needed to reach the sample before it.
    let stroke = |back: usize| -> Option<(usize, usize)> {
        let now = height(back)?;
        Some(match height(back + 1) {
            Some(before) if before < now => (before + 1, now),
            Some(before) if before > now => (now, before - 1),
            _ => (now, now),
        })
    };
    for x in 0..area.width {
        // Samples sit in fixed pairs, so the curve moves by half a cell at a time.
        let back = usize::from(area.width - 1 - x) * 2;
        let halves = [stroke(back + 1), stroke(back)];
        for y in 0..area.height {
            let below = usize::from(area.height - 1 - y) * 4;
            let mut dots = 0;
            for (half, stroke) in halves.iter().enumerate() {
                let Some((low, high)) = stroke else { continue };
                for (i, dot) in DOTS[half].iter().enumerate() {
                    if (*low..=*high).contains(&(below + i + 1)) {
                        dots |= dot;
                    }
                }
            }
            if dots == 0 {
                if (area.width - 1 - x).is_multiple_of(10) && y.is_multiple_of(2) {
                    put(buf, area, x, y, "·", fg(FAINT));
                }
                continue;
            }
            let color = if x + 1 == area.width { WHITE } else { GRAPH };
            let c = char::from_u32(0x2800 + dots).unwrap_or(' ');
            put(buf, area, x, y, c.encode_utf8(&mut [0; 4]), fg(color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graph_puts_the_newest_sample_last() {
        let area = Rect::new(0, 0, 3, 1);
        let mut buf = Buffer::empty(area);
        let data = VecDeque::from([0.0, 100.0]);
        graph(&mut buf, area, "", "", &data, 100.0);
        // Left half one dot (zero), right half the rise from there to the top.
        assert_eq!(buf[(2, 0)].symbol(), "\u{2878}");
        assert_eq!(buf[(0, 0)].symbol(), " ");
    }

    #[test]
    fn only_the_graph_itself_gets_the_screen_color() {
        let area = Rect::new(0, 0, 4, 3);
        let mut buf = Buffer::empty(area);
        buf.set_style(area, Style::new().bg(BLACK));
        graph(&mut buf, area, "A", "", &VecDeque::from([1.0]), 1.0);
        assert_eq!(buf[(0, 0)].bg, BLACK);
        assert!((0..4).all(|x| buf[(x, 1)].bg == SCREEN && buf[(x, 2)].bg == SCREEN));
    }

    #[test]
    fn a_steady_value_is_a_thin_line() {
        let area = Rect::new(0, 0, 4, 2);
        let mut buf = Buffer::empty(area);
        let data = VecDeque::from([50.0; 8]);
        graph(&mut buf, area, "", "", &data, 100.0);
        for x in 0..4 {
            // The top pair of dots in the lower row, nothing below it.
            assert_eq!(buf[(x, 1)].symbol(), "\u{2809}");
            assert!([" ", "·"].contains(&buf[(x, 0)].symbol()));
        }
    }

    #[test]
    fn long_model_names_keep_their_number() {
        let area = Rect::new(0, 0, 50, 3);
        let mut buf = Buffer::empty(area);
        Frame {
            number: 2,
            title: "GRAPHICS PROCESSOR",
            model: "NVIDIA GEFORCE RTX 2060",
            color: GREEN,
            lamp: DIM,
            foot: None,
        }
        .draw(&mut buf, area);
        let top: String = (0..50).map(|x| buf[(x, 0)].symbol()).collect();
        assert!(top.contains(" GEFORCE RTX 2060 "), "{top}");
        assert!(!top.contains("NVIDIA"), "{top}");
    }

    #[test]
    fn cut_text_ends_with_an_ellipsis() {
        assert_eq!(cut("abcdef", 10, 4), "abcdef");
        assert_eq!(cut("abcdefg", 10, 4), "abcde…");
    }

    #[test]
    fn meter_lights_its_share() {
        let area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(area);
        meter(&mut buf, area, 0.3, GREEN);
        let lit = buf.content.iter().filter(|c| c.symbol() == "▮").count();
        assert_eq!(lit, 3);
    }
}
