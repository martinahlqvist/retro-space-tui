mod layout;
mod panels;
mod theme;
mod widgets;

use chrono::Local;
use ratatui::{Frame, buffer::Buffer, layout::Rect, style::Style};

use crate::{
    app::{App, Level, Panel},
    collect::Snapshot,
};
use theme::*;
use widgets::*;

pub fn draw(frame: &mut Frame, app: &App) {
    render(frame.buffer_mut(), app);
}

fn render(buf: &mut Buffer, app: &App) {
    let area = buf.area;
    buf.set_style(area, Style::new().fg(GREEN).bg(BLACK));
    let Some(now) = &app.now else {
        let x = put(buf, area, 1, 0, "READING INSTRUMENTS ", fg(GREEN));
        if app.blink() {
            put(buf, area, x, 0, "█", fg(WHITE));
        }
        return;
    };
    let mut rows = Rows(area);
    header(buf, rows.top(1), app, now);
    let foot = rows.bottom(1);
    let mut hidden = 0;
    let mut sortable = app.focus == Some(Panel::Processes);
    if let Some(panel) = app.focus.filter(|_| area.height >= 6) {
        panels::draw(buf, rows.0, app, now, panel);
    } else if layout::is_compact(area) {
        panels::compact(buf, rows.0, app, now);
    } else {
        let shown = layout::arrange(area.width, rows.0);
        hidden = Panel::ALL.len() - shown.len();
        sortable = shown.iter().any(|(p, _)| *p == Panel::Processes);
        for (panel, rect) in shown {
            panels::draw(buf, rect, app, now, panel);
        }
    }
    footer(buf, foot, app, hidden, sortable);
}

fn header(buf: &mut Buffer, row: Rect, app: &App, now: &Snapshot) {
    let host = &now.host;
    // The colon blinks, but keeps its place.
    let format = if app.blink() { "%H:%M:%S" } else { "%H %M %S" };
    let clock = format!(" {} ", Local::now().format(format));
    let name = format!(" {} ", host.name.to_uppercase());
    let mut x = put(buf, row, 0, 0, &name, block(GREEN));
    let mut room = row.width.saturating_sub(x + clock.len() as u16);
    if row.width >= x + clock.len() as u16 {
        put_right(buf, row, x, 0, &clock, block(WHITE));
    }
    let date = Local::now().format("%Y-%m-%d").to_string();
    let items = [
        ("UPTIME", uptime(host.uptime)),
        ("DATE", date),
        ("SYSTEM", format!("LINUX {}", host.kernel.to_uppercase())),
        ("MAINBOARD", host.board.to_uppercase()),
    ];
    for (label, text) in items.iter().filter(|(_, t)| !t.is_empty()) {
        let len = (label.len() + text.chars().count() + 4) as u16;
        if len > room {
            break;
        }
        room -= len;
        x = put(buf, row, x, 0, &format!("  {label} "), fg(DIM));
        x = put(buf, row, x, 0, text, fg(WHITE)) + 1;
    }
    if room > 4 {
        let rule = "╱".repeat(room as usize - 2);
        put(buf, row, x + 1, 0, &rule, fg(FAINT));
    }
}

fn footer(buf: &mut Buffer, row: Rect, app: &App, hidden: usize, sortable: bool) {
    let (color, word, text) = if app.stale() {
        (RED, "NO SIGNAL", "READINGS ARE OUT OF DATE".to_owned())
    } else {
        let word = match app.level() {
            Level::Normal => "NORMAL",
            Level::Caution => "CAUTION",
            Level::Warning => "WARNING",
        };
        let text = app
            .current_alarm()
            .map_or("ALL READINGS WITHIN LIMITS".to_owned(), |a| a.text.clone());
        (level(app.level()), word, text)
    };
    // An alarm blinks between lit block and plain text, so the word itself never disappears.
    let style = if color == GREEN || app.blink() {
        block(color)
    } else {
        fg(color)
    };
    let x = put(buf, row, 0, 0, &format!(" {word} "), style);
    let x = put(
        buf,
        row,
        x + 1,
        0,
        &text,
        fg(if color == GREEN { DIM } else { color }),
    );
    let cursor = if app.blink() { "█" } else { " " };
    put_right(buf, row, x + 1, 0, cursor, fg(WHITE));
    let panel = if app.focus.is_some() {
        "0 ALL PANELS"
    } else {
        "1-6 PANEL"
    };
    let sort = if sortable { "S SORT   " } else { "" };
    let keys = &format!("{panel}   {sort}B BLINK   Q QUIT  ");
    let row = Rect {
        width: row.width.saturating_sub(1),
        ..row
    };
    put_right(buf, row, x + 2, 0, keys, fg(DIM));
    if hidden > 0 {
        let row = Rect {
            width: row.width.saturating_sub(keys.len() as u16),
            ..row
        };
        let note = format!("{hidden} HIDDEN   ");
        put_right(buf, row, x + 2, 0, &note, fg(YELLOW));
    }
}

fn uptime(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60);
    if d > 0 {
        format!("{d} D {h:02}:{m:02}")
    } else {
        format!("{h:02}:{m:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::*;

    fn app(hot: bool) -> App {
        let mut app = App::new();
        for i in 0..300 {
            app.update(Snapshot {
                host: Host {
                    name: "box".into(),
                    board: "TEST BOARD".into(),
                    kernel: "7.0.0".into(),
                    uptime: 100_000,
                },
                cpu: Cpu {
                    model: "AMD Ryzen 7 3700X".into(),
                    cores: 8,
                    load: f64::from(i % 100),
                    threads: vec![
                        Thread {
                            load: 40.0,
                            mhz: Some(3600.0)
                        };
                        16
                    ],
                    temp: Some(if hot { 95.0 } else { 40.0 }),
                    ..Cpu::default()
                },
                net: Some(Net {
                    name: "eth0".into(),
                    rx: 1e6,
                    ..Net::default()
                }),
                gpu: (!hot).then(Gpu::default),
                processes: vec![
                    Process {
                        pid: 4_194_304,
                        name: "a-rather-long-process-name åäö".into(),
                        user: "systemd-network".into(),
                        load: 100.0,
                        mem: 12 << 30,
                        age: 1.0,
                    };
                    50
                ],
                ..Snapshot::default()
            });
        }
        app
    }

    fn text(app: &App, w: u16, h: u16) -> String {
        let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
        render(&mut buf, app);
        buf.content.iter().map(|c| c.symbol()).collect()
    }

    /// Draws every size, with and without readings that raise alarms.
    fn draw_all_sizes(focus: Option<Panel>) {
        for hot in [false, true] {
            let mut app = app(hot);
            app.focus = focus;
            for w in (0..40).chain((40..260).step_by(9)) {
                for h in (0..30).chain((30..90).step_by(7)) {
                    text(&app, w, h);
                }
            }
        }
    }

    // One test per view, so that they run in parallel.
    #[test]
    fn no_size_panics_all_panels() {
        draw_all_sizes(None);
        text(&App::new(), 5, 1);
    }

    #[test]
    fn no_size_panics_processor() {
        draw_all_sizes(Some(Panel::Processor));
    }

    #[test]
    fn no_size_panics_graphics() {
        draw_all_sizes(Some(Panel::Graphics));
    }

    #[test]
    fn no_size_panics_memory() {
        draw_all_sizes(Some(Panel::Memory));
    }

    #[test]
    fn no_size_panics_network() {
        draw_all_sizes(Some(Panel::Network));
    }

    #[test]
    fn no_size_panics_storage() {
        draw_all_sizes(Some(Panel::Storage));
    }

    #[test]
    fn no_size_panics_processes() {
        draw_all_sizes(Some(Panel::Processes));
    }

    #[test]
    fn alarms_are_named_at_every_ordinary_size() {
        let app = app(true);
        for (w, h) in [(40, 10), (80, 24), (120, 35), (200, 60)] {
            let screen = text(&app, w, h);
            assert!(screen.contains("WARNING"), "{w}x{h}");
            assert!(screen.contains("PROCESSOR TEMP"), "{w}x{h}");
        }
    }

    #[test]
    fn a_full_terminal_shows_all_panels() {
        let screen = text(&app(false), 160, 45);
        for title in [
            "PROCESSOR",
            "GRAPHICS PROCESSOR",
            "MAIN MEMORY",
            "NETWORK INTERFACE",
            "INTERNAL STORAGE",
            "PROCESSES",
        ] {
            assert!(screen.contains(title), "{title}");
        }
    }

    #[test]
    fn uptime_counts_days() {
        assert_eq!(uptime(6660), "01:51");
        assert_eq!(uptime(90_000), "1 D 01:00");
    }
}
