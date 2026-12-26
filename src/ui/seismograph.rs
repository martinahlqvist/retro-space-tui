//! The load of each thread as a trace on paper that moves to the left. One mark is one sample,
//! and rest leaves the paper empty.

use std::collections::VecDeque;

use ratatui::{buffer::Buffer, layout::Rect, style::Color};

use super::{theme::*, widgets::*};
use crate::app::History;

/// Percent below which nothing is drawn.
const REST: f64 = 1.0;
/// Highest load in percent for each mark, and its color.
const MARKS: [(f64, &str, Color); 5] = [
    (20.0, ".", DIM),
    (40.0, "-", DIM),
    (60.0, "=", GREEN),
    (80.0, "I", GREEN),
    (100.0, "▯", BRIGHT),
];
/// Two columns are only used if each has room for this many samples.
const MIN_SAMPLES: u16 = 20;
/// With fewer traces than this for all threads together, the whole processor is shown instead.
const MIN_TRACES: usize = 4;
/// Most rows from one trace to the next when there is height to spare.
const MAX_SPACING: usize = 3;

/// The mark for a load in percent, `None` at rest.
fn mark(load: f64) -> Option<(&'static str, Color)> {
    if load < REST {
        return None;
    }
    let (_, mark, color) = MARKS
        .into_iter()
        .find(|(highest, ..)| load <= *highest)
        .unwrap_or(MARKS[MARKS.len() - 1]);
    Some((mark, color))
}

#[derive(Debug, PartialEq)]
struct Plan {
    columns: u16,
    /// Neighbouring threads that share a trace.
    merged: usize,
}

/// How to fit the threads, or `None` if there is only room for the whole processor.
fn plan(threads: usize, width: u16, height: u16) -> Option<Plan> {
    let rows = usize::from(height);
    if threads == 0 || rows == 0 {
        return None;
    }
    if threads <= rows {
        return Some(Plan {
            columns: 1,
            merged: 1,
        });
    }
    let fits_two = |merged| {
        let label = label(threads - 1, merged, threads).len().max(3) as u16;
        (width + 2) / 2 >= 2 + label + 1 + MIN_SAMPLES
    };
    if threads <= rows * 2 && fits_two(1) {
        return Some(Plan {
            columns: 2,
            merged: 1,
        });
    }
    let columns = if fits_two(2) { 2 } else { 1 };
    let traces = rows * usize::from(columns);
    (traces >= MIN_TRACES).then(|| Plan {
        columns,
        merged: threads.div_ceil(traces),
    })
}

/// "C04", or "C04-05" for merged threads.
fn label(first: usize, merged: usize, threads: usize) -> String {
    let digits = (threads - 1).to_string().len().max(2);
    let last = (first + merged).min(threads) - 1;
    if first == last {
        format!("C{first:0digits$}")
    } else {
        format!("C{first:0digits$}-{last:0digits$}")
    }
}

pub fn draw(buf: &mut Buffer, area: Rect, history: &History) {
    let threads = &history.threads;
    let Some(plan) = plan(threads.len(), area.width, area.height) else {
        total(buf, area, history);
        return;
    };
    let groups: Vec<&[VecDeque<f64>]> = threads.chunks(plan.merged).collect();
    let per_column = groups.len().div_ceil(usize::from(plan.columns));
    let spacing = (usize::from(area.height) / per_column).clamp(1, MAX_SPACING);
    let cells = split_columns(area, plan.columns);
    let label_width = label(0, plan.merged, threads.len()).len() as u16;
    for (i, group) in groups.iter().enumerate() {
        let row = Rect {
            y: area.y + (i % per_column * spacing) as u16,
            height: 1,
            ..cells[i / per_column]
        };
        let label = label(i * plan.merged, plan.merged, threads.len());
        put(buf, row, 0, 0, &label, fg(DIM));
        trace(buf, after(row, label_width + 1), group);
    }
}

/// One line for the whole processor, for small spaces.
pub fn total(buf: &mut Buffer, area: Rect, history: &History) {
    put(buf, area, 0, 0, "CPU", fg(GREEN));
    trace(buf, after(area, 6), std::slice::from_ref(&history.cpu));
}

/// What is left of the row after the first `n` cells.
fn after(row: Rect, n: u16) -> Rect {
    let n = n.min(row.width);
    Rect {
        x: row.x + n,
        width: row.width - n,
        ..row
    }
}

/// The newest sample is at the right edge. Several series give their highest value.
fn trace(buf: &mut Buffer, row: Rect, group: &[VecDeque<f64>]) {
    for x in 0..row.width {
        let back = usize::from(row.width - 1 - x);
        let load = group
            .iter()
            .filter_map(|series| series.get(series.len().checked_sub(back + 1)?).copied())
            .fold(0.0, f64::max);
        if let Some((mark, color)) = mark(load) {
            put(buf, row, x, 0, mark, fg(color));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn each_mark_ends_at_its_limit() {
        for (load, expected) in [
            (0.0, " "),
            (0.99, " "),
            (1.0, "."),
            (20.0, "."),
            (20.01, "-"),
            (40.0, "-"),
            (40.01, "="),
            (60.0, "="),
            (60.01, "I"),
            (80.0, "I"),
            (80.01, "▯"),
            (100.0, "▯"),
            (100.1, "▯"),
        ] {
            assert_eq!(mark(load).map_or(" ", |m| m.0), expected, "{load}");
        }
    }

    #[test]
    fn threads_are_split_before_they_are_merged() {
        let plan = |w, h| plan(16, w, h).map(|p| (p.columns, p.merged));
        assert_eq!(plan(48, 16), Some((1, 1)));
        assert_eq!(plan(50, 15), Some((2, 1)));
        assert_eq!(plan(48, 15), Some((1, 2)));
        assert_eq!(plan(76, 4), Some((2, 2)));
        assert_eq!(plan(76, 2), Some((2, 4)));
        assert_eq!(plan(76, 1), None);
        assert_eq!(plan(76, 0), None);
    }

    #[test]
    fn labels_name_the_merged_threads() {
        assert_eq!(label(0, 1, 16), "C00");
        assert_eq!(label(0, 2, 16), "C00-01");
        assert_eq!(label(15, 3, 16), "C15");
        assert_eq!(label(8, 4, 128), "C008-011");
    }

    #[test]
    fn marks_only_move_to_the_left() {
        let mut history = History {
            threads: vec![VecDeque::from([10.0, 90.0, 0.0, 50.0])],
            ..History::default()
        };
        let area = Rect::new(0, 0, 10, 1);
        let mut buf = Buffer::empty(area);
        draw(&mut buf, area, &history);
        assert_eq!(line(&buf, 0), "C00   .▯ =");
        history.threads[0].push_back(70.0);
        let mut buf = Buffer::empty(area);
        draw(&mut buf, area, &history);
        assert_eq!(line(&buf, 0), "C00  .▯ =I");
    }

    #[test]
    fn merged_threads_show_the_highest_load() {
        let history = History {
            threads: (0..8)
                .map(|i| VecDeque::from([f64::from(i) * 10.0]))
                .collect(),
            ..History::default()
        };
        let area = Rect::new(0, 0, 10, 4);
        let mut buf = Buffer::empty(area);
        draw(&mut buf, area, &history);
        assert_eq!(line(&buf, 0), "C00-01   .");
        assert_eq!(line(&buf, 3), "C06-07   I");
    }
}
