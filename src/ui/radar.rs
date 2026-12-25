//! Peers on a round screen. Distance from the middle is response time; the direction has no
//! meaning, but is always the same for the same address.

use std::{f64::consts::TAU, net::IpAddr, time::Duration};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Color,
    symbols::Marker,
    widgets::{
        Widget,
        canvas::{Canvas, Line, Points},
    },
};

use super::{theme::*, widgets::*};
use crate::{
    app::App,
    connections::{Connections, Peer},
};

/// Peers younger than this are marked as new.
const NEW: Duration = Duration::from_secs(10);
/// The rings end here, so that peers without a known distance can sit outside them.
const RIM: f64 = 0.88;
/// Room for a letter, the program and the response time.
const LIST_WIDTH: u16 = 22;
const SCOPE_HEIGHT: u16 = 7;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App) {
    let Some(connections) = &app.connections else {
        return;
    };
    // Cells are about twice as high as wide, which makes a circle twice as wide as high.
    let width = (area.height * 2).min(area.width.saturating_sub(LIST_WIDTH + 2));
    let mut list_area = area;
    if area.height >= SCOPE_HEIGHT && width >= SCOPE_HEIGHT * 2 {
        let height = width / 2;
        let scope_area = Rect {
            y: area.y + (area.height - height) / 2,
            width,
            height,
            ..area
        };
        scope(buf, scope_area, app, &connections.peers);
        list_area.x += width + 2;
        list_area.width -= width + 2;
    }
    list(buf, list_area, app, connections);
}

pub fn is_new(peer: &Peer) -> bool {
    peer.since.is_some_and(|s| s.elapsed() < NEW)
}

/// 0 to 1 for 0.1 to 1000 ms, so that each ring is ten times farther away than the last.
fn distance(ms: f64) -> f64 {
    ((ms.max(0.1).log10() + 1.0) / 4.0).clamp(0.0, 1.0)
}

/// Part of a turn, clockwise from the top.
fn direction(addr: IpAddr) -> f64 {
    let bytes = match addr {
        IpAddr::V4(a) => a.octets().to_vec(),
        IpAddr::V6(a) => a.octets().to_vec(),
    };
    // FNV-1a, with a final mix since only the high bits of it are well spread.
    let hash = bytes.iter().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(*b)).wrapping_mul(0x0100_0193)
    });
    let hash = (hash ^ (hash >> 15)).wrapping_mul(0x2c1b_3c6d);
    f64::from(hash ^ (hash >> 16)) / f64::from(u32::MAX)
}

fn point(turn: f64, radius: f64) -> (f64, f64) {
    ((turn * TAU).sin() * radius, (turn * TAU).cos() * radius)
}

fn scope(buf: &mut Buffer, area: Rect, app: &App, peers: &[Peer]) {
    let sweep = app.sweep();
    Canvas::default()
        .background_color(SCREEN)
        .marker(Marker::Braille)
        .x_bounds([-1.0, 1.0])
        .y_bounds([-1.0, 1.0])
        .paint(|ctx| {
            for ring in 1..=4 {
                let radius = RIM * f64::from(ring) / 4.0;
                let dots = if ring == 4 { 120 } else { 16 * ring };
                let coords: Vec<_> = (0..dots)
                    .map(|i| point(f64::from(i) / f64::from(dots), radius))
                    .collect();
                let color = if ring == 4 { DIM } else { FAINT };
                ctx.draw(&Points::new(&coords, color));
            }
            ctx.layer();
            // The beam and its fading trail.
            if let Some(sweep) = sweep {
                for (behind, color) in [(0.04, FAINT), (0.02, DIM), (0.0, GREEN)] {
                    let (x, y) = point(sweep - behind, RIM);
                    ctx.draw(&Line::new(0.0, 0.0, x, y, color));
                }
            }
        })
        .render(area, buf);

    let (w, h) = (f64::from(area.width), f64::from(area.height));
    let cell = |(x, y): (f64, f64)| {
        let place = |v: f64, size: f64| ((v + 1.0) / 2.0 * size).floor().clamp(0.0, size - 1.0);
        (place(x, w) as u16, place(-y, h) as u16)
    };
    if area.height >= 12 {
        for (label, ms) in [("1", 1.0), ("10", 10.0), ("100", 100.0)] {
            let (x, y) = cell((0.0, distance(ms) * RIM));
            put(buf, area, x, y, label, fg(DIM));
        }
    }
    let (x, y) = cell((0.0, 0.0));
    put(buf, area, x, y, "+", fg(WHITE));
    for peer in peers {
        let turn = direction(peer.addr);
        let radius = peer.rtt.map_or(1.0, |ms| distance(ms) * RIM);
        let (x, y) = cell(point(turn, radius));
        let letter = peer.letter.unwrap_or('*');
        put(
            buf,
            area,
            x,
            y,
            &letter.to_string(),
            fg(glow(app, peer, turn)).bold(),
        );
    }
}

/// Peers light up as the beam passes and then fade.
fn glow(app: &App, peer: &Peer, turn: f64) -> Color {
    if is_new(peer) {
        return if app.flicker() { YELLOW } else { DIM };
    }
    match app.sweep().map(|s| (s - turn).rem_euclid(1.0)) {
        None => BRIGHT,
        Some(behind) if behind < 0.12 => WHITE,
        Some(behind) if behind < 0.4 => BRIGHT,
        Some(_) => GREEN,
    }
}

fn list(buf: &mut Buffer, area: Rect, app: &App, connections: &Connections) {
    let mut rows = Rows(area);
    let peers = &connections.peers;
    if peers.is_empty() {
        put(buf, rows.top(1), 0, 0, "NO OPEN CONNECTIONS", fg(DIM));
        return;
    }
    if peers.iter().all(|p| p.rtt.is_none()) && rows.left() > 3 {
        put(buf, rows.top(1), 0, 0, "LATENCY NOT AVAILABLE", fg(YELLOW));
    }
    let room = usize::from(rows.left());
    let shown = if peers.len() > room {
        room.saturating_sub(1)
    } else {
        room
    };
    let latency_at = area.width.saturating_sub(8);
    let addr_at = if area.width >= 48 { 20 } else { latency_at };
    for peer in peers.iter().take(shown) {
        let row = rows.top(1);
        let new = is_new(peer);
        let letter = peer.letter.unwrap_or('*').to_string();
        let mark = if new && app.flicker() {
            block(YELLOW)
        } else {
            fg(YELLOW)
        };
        put(buf, row, 0, 0, &letter, mark);
        let program = if peer.program.is_empty() {
            "UNKNOWN"
        } else {
            &peer.program
        };
        let count = match peer.count {
            0 | 1 => String::new(),
            n => format!(" ×{n}"),
        };
        // The number of connections stays, a long name gives way.
        let end = addr_at.saturating_sub(1 + count.chars().count() as u16);
        let color = if peer.program.is_empty() { DIM } else { GREEN };
        let x = put(buf, row, 2, 0, &cut(program, end, 2), fg(color));
        put(buf, row, x, 0, &count, fg(color));
        if addr_at < latency_at {
            let end = latency_at.saturating_sub(1);
            let addr = peer.addr.to_string();
            put(buf, row, addr_at, 0, &cut(&addr, end, addr_at), fg(DIM));
        }
        match peer.rtt {
            Some(ms) => put_right(buf, row, latency_at, 0, &milliseconds(ms), fg(WHITE)),
            None => put_right(buf, row, latency_at, 0, "--", fg(DIM)),
        }
    }
    if peers.len() > shown {
        let more = format!("{} MORE", peers.len() - shown);
        put(buf, rows.top(1), 2, 0, &more, fg(YELLOW));
    }
}

fn milliseconds(ms: f64) -> String {
    let digits = usize::from(ms < 9.95);
    format!("{ms:.digits$} MS")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_ring_is_ten_times_farther_away() {
        for (ms, ring) in [
            (0.01, 0.0),
            (1.0, 1.0),
            (10.0, 2.0),
            (100.0, 3.0),
            (9e9, 4.0),
        ] {
            assert!((distance(ms) * 4.0 - ring).abs() < 1e-9, "{ms}");
        }
    }

    #[test]
    fn neighbouring_addresses_are_spread_out() {
        let mut quarters = [0; 4];
        for i in 0..100 {
            let turn = direction(IpAddr::from([10, 0, 9, i]));
            assert!((0.0..=1.0).contains(&turn));
            quarters[(turn * 3.999) as usize] += 1;
        }
        assert!(quarters.iter().all(|n| *n >= 10), "{quarters:?}");
    }
}
