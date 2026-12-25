//! The contents of each panel. Rows are handed out by importance; what does not fit is left out.

use std::collections::VecDeque;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

use super::{radar, theme::*, widgets::*};
use crate::{
    app::{App, CPU_TEMP, DISK_TEMP, DISK_USED, GPU_TEMP, Level, MEM_USED, Panel, Sort, percent},
    collect::{Interface, Kind, Snapshot},
    journal::{ERROR, WARNING},
};

/// Traffic below this (bytes per second) does not light an activity lamp.
const ACTIVE: f64 = 1000.0;
/// Seconds during which a process counts as just started.
const NEW: f64 = 5.0;
/// Smallest full scale of a rate graph, so that background noise stays small.
const RATE_SCALE: f64 = 100_000.0;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, now: &Snapshot, panel: Panel) {
    let alarm = app.panel_level(panel);
    let busy = match panel {
        Panel::Processor => now.cpu.load > 50.0,
        Panel::Graphics => now.gpu.as_ref().and_then(|g| g.load) > Some(50.0),
        Panel::Memory => false,
        Panel::Log => app.log_active(),
        Panel::Interfaces => now.interfaces.iter().any(|i| i.rx + i.tx > ACTIVE),
        Panel::Connections => app
            .connections
            .as_ref()
            .is_some_and(|c| c.peers.iter().any(radar::is_new)),
        Panel::Processes => now.processes.iter().any(|p| p.age < NEW),
        Panel::Network => now.net().is_some_and(|n| n.rx + n.tx > ACTIVE),
        Panel::Storage => now.storage.read + now.storage.write > ACTIVE,
    };
    let lamp = if alarm > Level::Normal {
        if app.blink() { level(alarm) } else { FAINT }
    } else if busy {
        if app.flicker() { YELLOW } else { FAINT }
    } else {
        DIM
    };
    let (title, model) = match panel {
        Panel::Processor => ("PROCESSOR", now.cpu.model.to_uppercase()),
        Panel::Graphics => (
            "GRAPHICS PROCESSOR",
            now.gpu
                .as_ref()
                .map(|g| g.model.to_uppercase())
                .unwrap_or_default(),
        ),
        Panel::Memory => ("MAIN MEMORY", gib(now.mem.total)),
        Panel::Network => (
            "NETWORK INTERFACE",
            now.net().map(|n| n.name.to_uppercase()).unwrap_or_default(),
        ),
        Panel::Storage => ("INTERNAL STORAGE", now.storage.model.to_uppercase()),
        Panel::Log => (
            "SYSTEM LOG",
            if app.only_warnings {
                "WARNINGS AND ERRORS".to_owned()
            } else {
                "ALL MESSAGES".to_owned()
            },
        ),
        Panel::Connections => (
            "CONNECTIONS",
            app.connections
                .as_ref()
                .map(|c| {
                    let open: usize = c.peers.iter().map(|p| p.count).sum();
                    format!("{open} OPEN  {} LOCAL", c.local)
                })
                .unwrap_or_default(),
        ),
        Panel::Interfaces => {
            let up = now.interfaces.iter().filter(|i| i.up).count();
            let down = now.interfaces.len() - up;
            ("ALL INTERFACES", format!("{up} UP  {down} DOWN"))
        }
        Panel::Processes => ("PROCESSES", format!("{} TOTAL", now.processes.len())),
    };
    let inner = Frame {
        number: panel.number(),
        title,
        model: &model,
        color: level(alarm),
        lamp,
    }
    .draw(buf, area);
    let rows = Rows(inner);
    match panel {
        Panel::Processor => processor(buf, rows, app, now),
        Panel::Graphics => graphics(buf, rows, app, now),
        Panel::Memory => memory(buf, rows, app, now),
        Panel::Network => network(buf, rows, app, now),
        Panel::Storage => storage(buf, rows, app, now),
        Panel::Processes => processes(buf, rows, app, now),
        Panel::Log => log(buf, rows, app),
        Panel::Interfaces => interfaces(buf, rows, app, now),
        Panel::Connections => radar::draw(buf, inner, app),
    }
}

fn processor(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let cpu = &now.cpu;
    percent_gauge(buf, rows.top(1), "LOAD", cpu.load, GREEN);
    temperature(buf, rows.top(1), cpu.temp, CPU_TEMP);

    let clocks = cpu.threads.iter().filter_map(|t| t.mhz);
    let [a, b, c] = cpu.load_avg;
    let mut list = vec![
        ("CORES", cpu.cores.to_string()),
        ("THREADS", cpu.threads.len().to_string()),
        (
            "FASTEST THREAD",
            clocks
                .max_by(f64::total_cmp)
                .map_or("N/A".into(), |m| format!("{:.2} GHZ", m / 1000.0)),
        ),
        ("LOAD AVG", format!("{a:.2} {b:.2} {c:.2}")),
    ];
    if cpu.l3_bytes > 0 {
        list.insert(2, ("L3 CACHE", format!("{} MB", cpu.l3_bytes >> 20)));
    }
    // Two columns put both threads of a core next to each other on common Ryzen processors.
    let columns = if rows.0.width >= 44 { 2 } else { 1 };
    let per_column = (cpu.threads.len() as u16).div_ceil(columns);
    if per_column > 0 && rows.left() >= per_column + 5 {
        rows.top(1);
        let grid = rows.top(per_column);
        rows.top(1);
        let cells = split_columns(grid, columns);
        for (i, thread) in cpu.threads.iter().enumerate() {
            let i = i as u16;
            let cell = Rect {
                y: grid.y + i % per_column,
                height: 1,
                ..cells[usize::from(i / per_column)]
            };
            put(buf, cell, 0, 0, &format!("{i:02}"), fg(DIM));
            let ghz = thread
                .mhz
                .map_or("  --".into(), |m| format!("{:.2}", m / 1000.0));
            put_right(buf, cell, 3, 0, &ghz, fg(GREEN));
            let bar = Rect {
                x: cell.x + 3,
                width: cell.width.saturating_sub(8),
                ..cell
            };
            meter(buf, bar, thread.load / 100.0, GREEN);
        }
    }
    footer_facts(buf, &mut rows, &list);
    percent_graph(buf, rows.0, "LOAD", &app.history.cpu);
}

fn graphics(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let Some(gpu) = &now.gpu else {
        put(
            buf,
            rows.0,
            0,
            0,
            "NO NVIDIA GRAPHICS PROCESSOR FOUND",
            fg(DIM),
        );
        return;
    };
    match gpu.load {
        Some(load) => percent_gauge(buf, rows.top(1), "LOAD", load, GREEN),
        None => gauge(buf, rows.top(1), "LOAD", 0.0, "N/A", GREEN),
    }
    percent_gauge(
        buf,
        rows.top(1),
        "VRAM",
        percent(gpu.mem_used, gpu.mem_total),
        GREEN,
    );
    temperature(buf, rows.top(1), gpu.temp, GPU_TEMP);
    let or_na = |v: Option<String>| v.unwrap_or("N/A".into());
    let list = [
        ("POWER", or_na(gpu.watts.map(|w| format!("{w:.0} W")))),
        ("FAN", or_na(gpu.fan.map(|f| format!("{f} %")))),
        ("CLOCK", or_na(gpu.mhz.map(|m| format!("{m} MHZ")))),
        ("VRAM USED", gib(gpu.mem_used)),
        ("VRAM TOTAL", gib(gpu.mem_total)),
        ("DRIVER", gpu.driver.clone()),
    ];
    footer_facts(buf, &mut rows, &list);
    percent_graph(buf, rows.0, "LOAD", &app.history.gpu);
}

fn memory(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let mem = &now.mem;
    let used = mem.total - mem.available;
    let load = percent(used, mem.total);
    percent_gauge(
        buf,
        rows.top(1),
        "USED",
        load,
        level(Level::of(load, MEM_USED)),
    );
    let swap = mem.swap_total - mem.swap_free;
    if mem.swap_total > 0 {
        percent_gauge(
            buf,
            rows.top(1),
            "SWAP",
            percent(swap, mem.swap_total),
            GREEN,
        );
    }
    let list = [
        ("IN USE", gib(used)),
        ("AVAILABLE", gib(mem.available)),
        ("FILE CACHE", gib(mem.cached)),
        ("SWAP USED", gib(swap)),
    ];
    footer_facts(buf, &mut rows, &list);
    percent_graph(buf, rows.0, "USED", &app.history.mem);
}

fn network(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let Some(net) = now.net() else {
        put(buf, rows.0, 0, 0, "NO CONNECTION", fg(YELLOW));
        return;
    };
    let h = &app.history;
    activity(buf, rows.top(1), app, "RECEIVE", net.rx, &h.rx);
    activity(buf, rows.top(1), app, "TRANSMIT", net.tx, &h.tx);
    let kind = kind(net.kind);
    let list = [
        ("TYPE", kind.to_owned()),
        (
            "LINK",
            net.mbit.map_or("N/A".into(), |m| format!("{m} MBIT/S")),
        ),
        ("CONNECTIONS", now.connections.to_string()),
        ("RECEIVED", bytes(net.rx_total as f64)),
        ("SENT", bytes(net.tx_total as f64)),
    ];
    footer_facts(buf, &mut rows, &list);
    rate_graphs(buf, rows.0, ("RECEIVE", &h.rx), ("TRANSMIT", &h.tx));
}

fn storage(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let s = &now.storage;
    let h = &app.history;
    // The fullest file system first, it is the one that matters when space is short.
    let mut list: Vec<_> = s.filesystems.iter().collect();
    list.sort_by(|a, b| percent(b.used, b.total).total_cmp(&percent(a.used, a.total)));
    if let Some(fs) = list.first() {
        filesystem(buf, rows.top(1), fs);
    }
    activity(buf, rows.top(1), app, "READ", s.read, &h.read);
    activity(buf, rows.top(1), app, "WRITE", s.write, &h.write);
    for fs in list.iter().skip(1).take(6) {
        if rows.left() > 0 {
            filesystem(buf, rows.top(1), fs);
        }
    }
    let mut info = vec![("CAPACITY", bytes(s.size as f64))];
    if let Some(fs) = s.filesystems.iter().find(|f| f.mount == "/") {
        info.push(("FREE ON /", bytes((fs.total - fs.used) as f64)));
    }
    if let Some(t) = s.temp {
        info.push(("TEMPERATURE", format!("{t:.0} °C")));
    }
    footer_facts(buf, &mut rows, &info);
    rate_graphs(buf, rows.0, ("READ", &h.read), ("WRITE", &h.write));
}

fn processes(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let width = rows.0.width;
    // Columns from the right edge: load, memory, then a bar and the user if there is room.
    let bar = if width >= 90 { width / 4 } else { 0 };
    let user = if width >= 64 { 12 } else { 0 };
    let load_at = width.saturating_sub(7);
    let mem_at = load_at.saturating_sub(bar + 10);
    let user_at = mem_at.saturating_sub(user);
    let column = |row: Rect, from: u16, to: u16| Rect {
        x: row.x + from.min(row.width),
        width: to.min(row.width).saturating_sub(from),
        ..row
    };

    let head = rows.top(1);
    let sorted = |by| fg(if app.sort == by { YELLOW } else { DIM });
    put_right(buf, column(head, 2, 9), 0, 0, "PID", fg(DIM));
    put(buf, column(head, 11, user_at), 0, 0, "NAME", fg(DIM));
    if user > 0 {
        put(buf, column(head, user_at, mem_at), 0, 0, "USER", fg(DIM));
    }
    let mem_head = column(head, mem_at, mem_at + 10);
    put_right(buf, mem_head, 0, 0, "MEMORY", sorted(Sort::Memory));
    put_right(
        buf,
        column(head, load_at, width),
        0,
        0,
        "LOAD",
        sorted(Sort::Load),
    );

    screen(buf, rows.0);
    for p in now.processes.iter().take(usize::from(rows.left())) {
        let row = rows.top(1);
        // A process that just started has a blinking lamp.
        if p.age < NEW {
            put(
                buf,
                row,
                0,
                0,
                "■",
                fg(if app.flicker() { YELLOW } else { FAINT }),
            );
        }
        let active = p.load >= 0.05;
        let name = if active { BRIGHT } else { GREEN };
        put_right(buf, column(row, 2, 9), 0, 0, &p.pid.to_string(), fg(DIM));
        put(
            buf,
            column(row, 11, user_at.saturating_sub(1)),
            0,
            0,
            &p.name,
            fg(name),
        );
        if user > 0 {
            put(buf, column(row, user_at, mem_at), 0, 0, &p.user, fg(DIM));
        }
        let mem = column(row, mem_at, mem_at + 10);
        put_right(buf, mem, 0, 0, &mib(p.mem), fg(GREEN));
        if bar > 0 {
            let bar = column(row, mem_at + 12, load_at);
            meter(buf, bar, p.load / 100.0, GREEN);
        }
        let load = format!("{:.1} %", p.load);
        let style = if active { value() } else { fg(DIM) };
        put_right(buf, column(row, load_at, width), 0, 0, &load, style);
    }
}

/// Gives the contents of a panel the screen color, all the way out to the frame.
fn screen(buf: &mut Buffer, area: Rect) {
    let area = Rect {
        x: area.x.saturating_sub(1),
        width: area.width + 2,
        ..area
    };
    buf.set_style(area.intersection(buf.area), Style::new().bg(SCREEN));
}

fn log(buf: &mut Buffer, mut rows: Rows, app: &App) {
    screen(buf, rows.0);
    match &app.failed {
        Some(failed) if !failed.is_empty() => {
            let row = rows.top(1);
            let x = put(buf, row, 0, 0, " FAILED ", block(YELLOW));
            put(
                buf,
                row,
                x + 1,
                0,
                &cut(&failed.join("  "), row.width, x + 1),
                fg(YELLOW),
            );
        }
        Some(_) => {}
        None => {
            put(buf, rows.top(1), 0, 0, "STATE OF SERVICES UNKNOWN", fg(DIM));
        }
    }
    if app.log_ended {
        put(
            buf,
            rows.top(1),
            0,
            0,
            "THE SYSTEM JOURNAL IS NOT AVAILABLE",
            fg(YELLOW),
        );
    }
    let lines = if app.only_warnings {
        &app.warnings
    } else {
        &app.log
    };
    // Within a day the time says it all, older lines show their date instead.
    let day_ago = chrono::Local::now() - chrono::TimeDelta::days(1);
    let source_width = if rows.0.width >= 80 { 18 } else { 12 };
    // Lines whose turn to be typed has not come do not exist yet.
    let lines: Vec<_> = lines
        .iter()
        .filter_map(|l| Some((l, app.typed(l)?)))
        .collect();
    let skip = lines.len().saturating_sub(usize::from(rows.left()));
    for (i, &(line, typed)) in lines.iter().enumerate().skip(skip) {
        let row = rows.top(1);
        // The marks carry the severity on screens with a single color.
        let (mark, color) = match line.priority {
            ..=ERROR => ("!!", RED),
            WARNING => ("! ", YELLOW),
            7.. => ("  ", DIM),
            _ => ("  ", GREEN),
        };
        let format = if line.time > day_ago {
            "%H:%M:%S"
        } else {
            "%m-%d"
        };
        put(
            buf,
            row,
            0,
            0,
            &line.time.format(format).to_string(),
            fg(DIM),
        );
        put(buf, row, 9, 0, mark, fg(color));
        let source = Rect {
            width: row.width.min(12 + source_width),
            ..row
        };
        put(
            buf,
            source,
            12,
            0,
            &cut(&line.source, source.width, 12),
            fg(DIM),
        );
        let x = 13 + source_width;
        let end = put(buf, row, x, 0, &cut(&line.text, row.width, x), fg(color));
        if typed < end {
            // The rest of the row is still to come, with the cursor in front of it.
            let rest = " ".repeat(usize::from(row.width.saturating_sub(typed)));
            put(buf, row, typed, 0, &rest, fg(color));
            put(buf, row, typed, 0, "█", fg(WHITE));
        } else if i + 1 == lines.len() && !app.log_ended && app.blink() {
            // After the newest line it waits and blinks.
            put(buf, row, end + 1, 0, "█", fg(WHITE));
        }
    }
}

fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Wired => "ETHERNET",
        Kind::Wireless => "WIRELESS",
        Kind::Virtual => "VIRTUAL",
    }
}

/// A table of the interfaces, and below it graphs for as many as there is room for.
fn interfaces(buf: &mut Buffer, mut rows: Rows, app: &App, now: &Snapshot) {
    let width = rows.0.width;
    let wide = width >= 60;
    let totals = width >= 84;
    let head = rows.top(1);
    let mut line = |row: Rect, i: Option<&Interface>| {
        let (style, dim) = match i {
            Some(i) if i.up => (value(), fg(GREEN)),
            _ => (fg(DIM), fg(DIM)),
        };
        // Columns from the right edge.
        let mut right = row.width;
        let mut column = |size: u16, text: String, style| {
            let start = right.saturating_sub(size);
            let cell = Rect {
                x: row.x + start,
                width: right - start,
                ..row
            };
            put_right(buf, cell, 0, 0, &text, style);
            right = start;
        };
        let rate = |v: f64| format!("{}/S", bytes(v));
        if totals {
            column(
                11,
                i.map_or("SENT".into(), |i| bytes(i.tx_total as f64)),
                dim,
            );
            column(
                11,
                i.map_or("RECEIVED".into(), |i| bytes(i.rx_total as f64)),
                dim,
            );
        }
        column(11, i.map_or("TRANSMIT".into(), |i| rate(i.tx)), style);
        column(11, i.map_or("RECEIVE".into(), |i| rate(i.rx)), style);
        if wide {
            let link = |i: &Interface| {
                i.mbit
                    .map_or(kind(i.kind).to_owned(), |m| format!("{m} MBIT/S"))
            };
            column(14, i.map_or("LINK".into(), link), dim);
        }
        let (state, color) = match i {
            None => ("STATE", DIM),
            Some(i) if !i.up => ("DOWN", DIM),
            Some(Interface { route: Some(0), .. }) => ("DEFAULT", WHITE),
            Some(Interface { route: Some(_), .. }) => ("RESERVE", YELLOW),
            Some(_) => ("UP", GREEN),
        };
        let state_at = right.saturating_sub(8);
        put(buf, row, state_at, 0, state, fg(color));
        let name = i.map_or("NAME".into(), |i| i.name.to_uppercase());
        let end = state_at.saturating_sub(1);
        put(buf, row, 2, 0, &cut(&name, end, 2), dim);
        if let Some(i) = i {
            let lamp = match (i.rx + i.tx > ACTIVE, app.flicker()) {
                (true, true) => YELLOW,
                (true, false) => DIM,
                (false, _) => FAINT,
            };
            put(buf, row, 0, 0, "■", fg(lamp));
        }
    };
    line(head, None);
    for i in &now.interfaces {
        line(rows.top(1), Some(i));
    }

    let up: Vec<_> = now.interfaces.iter().filter(|i| i.up).collect();
    let count = up.len().min(usize::from(rows.left().saturating_sub(1) / 4));
    if count == 0 {
        return;
    }
    rows.top(1);
    for (n, i) in up.iter().take(count).enumerate() {
        let area = rows.top(rows.left() / (count - n) as u16);
        if let Some((rx, tx)) = app.history.interfaces.get(&i.name) {
            let name = i.name.to_uppercase();
            let captions = (format!("{name} RECEIVE"), format!("{name} TRANSMIT"));
            rate_graphs(buf, area, (&captions.0, rx), (&captions.1, tx));
        }
    }
}

fn filesystem(buf: &mut Buffer, row: Rect, fs: &crate::collect::Filesystem) {
    let used = percent(fs.used, fs.total);
    let label: String = fs.mount.chars().take(5).collect();
    percent_gauge(buf, row, &label, used, level(Level::of(used, DISK_USED)));
}

/// Small windows: one line per reading, no frames.
pub fn compact(buf: &mut Buffer, area: Rect, app: &App, now: &Snapshot) {
    let mut rows = Rows(area);
    let mut line = |label: &str, value: Option<f64>, color: Color| {
        if let Some(v) = value
            && rows.left() > 0
        {
            percent_gauge(buf, rows.top(1), label, v, color);
        }
    };
    let gpu = now.gpu.as_ref();
    let mem = percent(now.mem.total - now.mem.available, now.mem.total);
    let root = now.storage.filesystems.iter().find(|f| f.mount == "/");
    line("CPU", Some(now.cpu.load), GREEN);
    line("GPU", gpu.and_then(|g| g.load), GREEN);
    line("MEM", Some(mem), level(Level::of(mem, MEM_USED)));
    let disk = root.map(|f| percent(f.used, f.total));
    line(
        "DISK",
        disk,
        level(Level::of(disk.unwrap_or(0.0), DISK_USED)),
    );
    if let Some(net) = now.net() {
        activity(buf, rows.top(1), app, "RX", net.rx, &app.history.rx);
        activity(buf, rows.top(1), app, "TX", net.tx, &app.history.tx);
    }
    for (label, temp, limits) in [
        ("CPU", now.cpu.temp, CPU_TEMP),
        ("GPU", gpu.and_then(|g| g.temp), GPU_TEMP),
        ("DISK", now.storage.temp, DISK_TEMP),
    ] {
        if let Some(t) = temp {
            let row = rows.top(1);
            let color = level(Level::of(t, limits));
            gauge(buf, row, label, t / 100.0, &format!("{t:.0} °C"), color);
        }
    }
}

fn percent_gauge(buf: &mut Buffer, row: Rect, label: &str, value: f64, color: Color) {
    gauge(
        buf,
        row,
        label,
        value / 100.0,
        &format!("{value:.0} %"),
        color,
    );
}

fn temperature(buf: &mut Buffer, row: Rect, temp: Option<f64>, limits: (f64, f64)) {
    match temp {
        Some(t) => {
            let color = level(Level::of(t, limits));
            gauge(buf, row, "TEMP", t / 100.0, &format!("{t:.0} °C"), color);
        }
        None => gauge(buf, row, "TEMP", 0.0, "N/A", GREEN),
    }
}

/// A lamp that flickers during traffic, the current rate and the highest seen.
fn activity(
    buf: &mut Buffer,
    row: Rect,
    app: &App,
    label: &str,
    rate: f64,
    history: &VecDeque<f64>,
) {
    let lamp = match (rate > ACTIVE, app.flicker()) {
        (true, true) => YELLOW,
        (true, false) => DIM,
        (false, _) => FAINT,
    };
    put(buf, row, 0, 0, "■", fg(lamp));
    put(buf, row, 2, 0, label, fg(GREEN));
    let x = put(buf, row, 11, 0, &format!("{:>9}/S", bytes(rate)), value());
    let peak = format!("PEAK {}/S", bytes(peak(history)));
    put_right(buf, row, x + 1, 0, &peak, fg(YELLOW));
}

/// Facts go to the bottom of the panel, but only where a graph still has room above them.
fn footer_facts(buf: &mut Buffer, rows: &mut Rows, list: &[(&str, String)]) {
    let needed = fact_rows(rows.0.width, list.len());
    if rows.left() >= needed + 4 {
        facts(buf, rows.bottom(needed), list);
        rows.bottom(1);
    }
}

fn percent_graph(buf: &mut Buffer, area: Rect, what: &str, data: &VecDeque<f64>) {
    let shown = visible(data, area.width);
    let top = shown.fold(0.0, f64::max);
    let caption = format!("{what}, LAST {}", span(area.width));
    graph(
        buf,
        area,
        &caption,
        &format!("PEAK {top:.0} %"),
        data,
        100.0,
    );
}

/// Two rate graphs, side by side when wide and otherwise stacked, each with its own scale.
fn rate_graphs(buf: &mut Buffer, area: Rect, a: (&str, &VecDeque<f64>), b: (&str, &VecDeque<f64>)) {
    let halves = if area.height >= 10 {
        let h = area.height / 2;
        [
            Rect { height: h, ..area },
            Rect {
                y: area.y + h,
                height: area.height - h,
                ..area
            },
        ]
    } else {
        let w = area.width.saturating_sub(2) / 2;
        [
            Rect { width: w, ..area },
            Rect {
                x: area.right() - w,
                width: w,
                ..area
            },
        ]
    };
    for ((what, data), half) in [a, b].into_iter().zip(halves) {
        let max = visible(data, half.width).fold(RATE_SCALE, f64::max);
        let caption = format!("{what}, {}", span(half.width));
        let note = format!("SCALE {}/S", bytes(max));
        graph(buf, half, &caption, &note, data, max);
    }
}

/// The samples a graph of this width has room for.
fn visible(data: &VecDeque<f64>, width: u16) -> impl Iterator<Item = f64> {
    data.iter().rev().take(usize::from(width) * 2).copied()
}

/// One sample per second, two samples per cell.
fn span(width: u16) -> String {
    let secs = width * 2;
    if secs >= 120 {
        format!("{} MIN {:02} S", secs / 60, secs % 60)
    } else {
        format!("{secs} S")
    }
}

fn peak(data: &VecDeque<f64>) -> f64 {
    data.iter().copied().fold(0.0, f64::max)
}

fn gib(n: u64) -> String {
    format!("{:.1} GIB", n as f64 / f64::from(1 << 30))
}

fn mib(n: u64) -> String {
    let mib = n as f64 / f64::from(1 << 20);
    if mib < 1000.0 {
        format!("{mib:.0} MIB")
    } else {
        gib(n)
    }
}

/// Decimal units, as on the label of a drive.
fn bytes(n: f64) -> String {
    let mut n = n;
    for unit in ["B", "KB", "MB", "GB"] {
        if n < 999.5 {
            let digits = usize::from(n < 99.95 && unit != "B");
            return format!("{n:.digits$} {unit}");
        }
        n /= 1000.0;
    }
    format!("{n:.1} TB")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_use_decimal_units() {
        assert_eq!(bytes(0.0), "0 B");
        assert_eq!(bytes(1500.0), "1.5 KB");
        assert_eq!(bytes(999_900.0), "1.0 MB");
        assert_eq!(bytes(1.0002e12), "1.0 TB");
    }
}
