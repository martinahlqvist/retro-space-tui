mod layout;
mod panels;
mod radar;
mod seismograph;
mod theme;
mod widgets;

use chrono::Local;
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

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
    paint(buf, app);
    tint(buf, app.scheme);
}

fn paint(buf: &mut Buffer, app: &App) {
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
    let focus = app.focus.filter(|_| area.height >= 6);
    // Several windows with one panel each would otherwise all show the same clock.
    if focus.is_none() {
        header(buf, rows.top(1), app, now);
    }
    let foot = rows.bottom(1);
    let mut shown = Vec::new();
    // A router seldom has a graphics processor, but it has several interfaces.
    let second = if now.gpu.is_some() {
        Some(Panel::Graphics)
    } else {
        (now.interfaces.len() > 1).then_some(Panel::Interfaces)
    };
    // The panel that was not chosen does not count as hidden.
    let total = Panel::ALL.len() - 2 + usize::from(second.is_some());
    if let Some(panel) = focus {
        panels::draw(buf, rows.0, app, now, panel, false);
        shown.push(panel);
    } else if layout::is_compact(area) {
        panels::compact(buf, rows.0, app, now);
    } else {
        let arranged = layout::arrange(area.width, rows.0, second);
        let gathered = arranged.iter().any(|(p, _)| *p == Panel::Temperatures);
        for (panel, rect) in arranged {
            panels::draw(buf, rect, app, now, panel, gathered);
            shown.push(panel);
        }
    }
    footer(buf, foot, app, &shown, total);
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

fn footer(buf: &mut Buffer, row: Rect, app: &App, shown: &[Panel], total: usize) {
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
    let panel = if app.focus.is_some() {
        "0 ALL PANELS"
    } else {
        "1-9 T PANEL"
    };
    // In order of importance, as many as there is room for.
    let hidden = format!("{} HIDDEN", total.saturating_sub(shown.len()));
    let missing = app.focus.is_none() && shown.len() < total;
    let mut room = row.width.saturating_sub(x + 3);
    let mut hints: Vec<(&str, Color)> = [
        (missing, hidden.as_str(), YELLOW),
        (true, "Q QUIT", DIM),
        (true, panel, DIM),
        (shown.contains(&Panel::Processes), "S SORT", DIM),
        (shown.contains(&Panel::Log), "L LOG LEVEL", DIM),
        (true, "B BLINK", DIM),
        (true, "C COLOR", DIM),
    ]
    .into_iter()
    .filter(|(wanted, ..)| *wanted)
    .map_while(|(_, text, color)| {
        room = room.checked_sub(text.len() as u16 + 3)?;
        Some((text, color))
    })
    .collect();
    // Quit is best known and goes last on the line.
    if let Some(quit) = hints.iter().position(|(t, _)| *t == "Q QUIT") {
        let quit = hints.remove(quit);
        hints.push(quit);
    }
    let width: u16 = hints.iter().map(|(t, _)| t.len() as u16 + 3).sum();
    // The last one has no gap after it, only one cell of air.
    let mut x = row.width.saturating_sub(width.saturating_sub(2));
    for (text, color) in hints {
        x = put(buf, row, x, 0, text, fg(color)) + 3;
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
    use crate::{
        app::{Message, Scheme},
        collect::*,
        connections::{Connections, Peer},
        journal::LogLine,
    };

    fn app(hot: bool) -> App {
        let mut app = App::new();
        for i in 0..300 {
            app.update(Snapshot {
                host: Host {
                    name: "box".into(),
                    board: "TEST BOARD".into(),
                    kernel: "7.0.0".into(),
                    uptime: 100_000,
                    temp: hot.then_some(75.0),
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
                interfaces: ["eth0", "a-long-name0", "docker0", "eth1"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| Interface {
                        name: name.into(),
                        up: i < 3,
                        route: (i < 2).then_some(i),
                        rx: 1e6 * i as f64,
                        mbit: Some(1000),
                        ..Interface::default()
                    })
                    .collect(),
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
        for priority in 0..8 {
            app.handle(Message::Log {
                line: LogLine {
                    time: Local::now(),
                    priority,
                    source: "a-rather-long-source-name".into(),
                    text: "åäö 日本語 ".repeat(40),
                    typed_from: None,
                },
                listed: false,
            });
        }
        app.handle(Message::Connections(Connections {
            local: 3,
            peers: (0..40)
                .map(|i| Peer {
                    addr: [10, 0, 9, i].into(),
                    letter: (i < 26).then_some(char::from(b'A' + i % 26)),
                    program: "a-long-program".into(),
                    count: usize::from(i),
                    rtt: (!hot).then_some(f64::from(i) * 9.0),
                    since: hot.then(std::time::Instant::now),
                })
                .collect(),
        }));
        if hot {
            app.handle(Message::Failed(Some(vec!["broken.service".into(); 9])));
            app.handle(Message::LogEnded);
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
    fn no_size_panics_log() {
        draw_all_sizes(Some(Panel::Log));
    }

    #[test]
    fn no_size_panics_connections() {
        draw_all_sizes(Some(Panel::Connections));
    }

    #[test]
    fn no_size_panics_interfaces() {
        draw_all_sizes(Some(Panel::Interfaces));
    }

    #[test]
    fn no_size_panics_temperatures() {
        draw_all_sizes(Some(Panel::Temperatures));
    }

    #[test]
    fn a_scheme_replaces_all_green_but_no_text() {
        let mut app = app(false);
        app.blinking = false;
        app.log.clear();
        let mut screen = |scheme| {
            app.scheme = scheme;
            let mut buf = Buffer::empty(Rect::new(0, 0, 160, 45));
            render(&mut buf, &app);
            buf
        };
        let green = screen(Scheme::Green);
        for scheme in [Scheme::Blue, Scheme::Amber] {
            let other = screen(scheme);
            for (a, b) in green.content.iter().zip(&other.content) {
                for color in [b.fg, b.bg] {
                    let changed = [BLACK, FAINT, DIM, GREEN, BRIGHT, WHITE];
                    assert!(!changed.contains(&color), "{scheme:?} {color:?}");
                }
                // The clock may have moved on between the two.
                let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
                assert!(a.symbol() == b.symbol() || digits(a.symbol()));
            }
        }
    }

    #[test]
    fn one_panel_in_full_has_no_header() {
        let mut app = app(false);
        assert!(text(&app, 120, 30).contains("UPTIME"));
        app.focus = Some(Panel::Log);
        let screen = text(&app, 120, 30);
        assert!(!screen.contains("UPTIME"));
        assert!(screen.starts_with('┏'));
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
            "SYSTEM LOG",
            "CONNECTIONS",
        ] {
            assert!(screen.contains(title), "{title}");
        }
    }

    #[test]
    fn temperatures_are_gathered_below_the_processor() {
        let screen = text(&app(false), 160, 45);
        assert!(screen.contains("[40C]"));
        assert!(screen.contains("[--]"));
        assert!(!text(&app(false), 80, 24).contains("[40C]"));
        let mut app = app(false);
        app.focus = Some(Panel::Temperatures);
        assert!(text(&app, 80, 24).contains("[40C]"));
    }

    #[test]
    fn memory_temperature_is_shown_only_with_a_sensor() {
        let mut app = app(false);
        app.focus = Some(Panel::Temperatures);
        app.now.as_mut().unwrap().host.temp = Some(34.0);
        let screen = text(&app, 80, 24);
        assert!(screen.contains("MB") && screen.contains("[34C]"));
        assert!(!screen.contains("RAM"));
        app.now.as_mut().unwrap().mem.temp = Some(41.0);
        let screen = text(&app, 80, 24);
        assert!(screen.contains("RAM") && screen.contains("[41C]"));
    }

    #[test]
    fn drives_that_do_not_fit_show_the_highest_temperature() {
        let mut app = app(false);
        let drive = |name: &str, temp| Drive {
            name: name.into(),
            temp: Some(temp),
        };
        let drives = &mut app.now.as_mut().unwrap().storage.drives;
        *drives = vec![drive("sda", 31.0), drive("sdb", 33.0)];
        let screen = text(&app, 160, 45);
        assert!(screen.contains("SDA") && screen.contains("[31C]") && screen.contains("[33C]"));
        let drives = &mut app.now.as_mut().unwrap().storage.drives;
        drives.extend(["sdc", "sdd", "sde"].map(|name| drive(name, 35.0)));
        let screen = text(&app, 160, 45);
        assert!(screen.contains("DISKS") && screen.contains("[35C]"));
        assert!(!screen.contains("SDA"));
    }

    #[test]
    fn a_missing_graphics_processor_leaves_no_trace() {
        let screen = text(&app(true), 160, 45);
        assert!(!screen.contains("GRAPHICS"));
        assert!(screen.contains("ALL INTERFACES"));
        assert!(!screen.contains("HIDDEN"));
    }

    #[test]
    fn a_new_log_line_is_typed_from_the_left() {
        let mut app = app(false);
        app.focus = Some(Panel::Log);
        let ago = std::time::Duration::from_millis(700);
        app.log.clear();
        app.log.push_back(LogLine {
            time: Local::now(),
            priority: 6,
            source: "source".into(),
            text: "x".repeat(60),
            typed_from: std::time::Instant::now().checked_sub(ago),
        });
        let screen = text(&app, 120, 20);
        let typed = screen.matches('x').count();
        // 700 ms is 42 columns, of which 31 are time and source.
        assert!((8..40).contains(&typed), "{typed}");
        assert!(screen.contains("x█ "));
        app.blinking = false;
        assert_eq!(text(&app, 120, 20).matches('x').count(), 60);
    }

    #[test]
    fn uptime_counts_days() {
        assert_eq!(uptime(6660), "01:51");
        assert_eq!(uptime(90_000), "1 D 01:00");
    }
}
