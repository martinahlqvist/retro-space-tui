//! Decides which panels fit and where. Panels are dropped, never squeezed until unreadable.

use ratatui::layout::{Constraint, Layout, Rect};

use crate::app::Panel;

/// Below this size only the gauges are shown, without frames.
const FRAMED: (u16, u16) = (60, 20);
const TWO_COLUMNS: u16 = 100;
const THREE_COLUMNS: u16 = 150;

pub fn is_compact(area: Rect) -> bool {
    area.width < FRAMED.0 || area.height < FRAMED.1
}

/// Smallest useful height including the frame, and share of the space left over.
fn size(panel: Panel) -> (u16, u16) {
    match panel {
        Panel::Processor => (4, 5),
        Panel::Graphics => (5, 3),
        Panel::Memory => (4, 2),
        Panel::Network => (4, 3),
        Panel::Storage => (5, 2),
        Panel::Processes => (6, 4),
    }
}

/// `width` is the terminal's width, `body` the area between header and footer.
pub fn arrange(width: u16, body: Rect) -> Vec<(Panel, Rect)> {
    use Panel::*;
    // Within a column the most important panel comes first and is dropped last.
    let columns: &[&[Panel]] = if width >= THREE_COLUMNS {
        &[
            &[Processor, Processes],
            &[Graphics, Memory],
            &[Network, Storage],
        ]
    } else if width >= TWO_COLUMNS {
        &[
            &[Processor, Memory, Processes],
            &[Graphics, Network, Storage],
        ]
    } else {
        &[&[Processor, Graphics, Memory, Network, Storage, Processes]]
    };
    let areas = Layout::horizontal(columns.iter().map(|_| Constraint::Fill(1)))
        .spacing(1)
        .split(body);
    columns
        .iter()
        .zip(areas.iter())
        .flat_map(|(panels, area)| stack(panels, *area))
        .collect()
}

fn stack(panels: &[Panel], area: Rect) -> Vec<(Panel, Rect)> {
    let mut used = 0;
    let fitting: Vec<Panel> = panels
        .iter()
        .copied()
        .take_while(|p| {
            used += size(*p).0;
            used <= area.height
        })
        .collect();
    let mut spare = area.height - fitting.iter().map(|p| size(*p).0).sum::<u16>();
    let mut shares: u16 = fitting.iter().map(|p| size(*p).1).sum();
    let mut y = area.y;
    fitting
        .into_iter()
        .map(|panel| {
            let (min, share) = size(panel);
            let extra = (u32::from(spare) * u32::from(share) / u32::from(shares)) as u16;
            spare -= extra;
            shares -= share;
            let rect = Rect::new(area.x, y, area.width, min + extra);
            y += rect.height;
            (panel, rect)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panels(w: u16, h: u16) -> Vec<(Panel, Rect)> {
        arrange(w, Rect::new(0, 1, w, h))
    }

    #[test]
    fn everything_fits_from_two_columns_up() {
        assert_eq!(panels(100, 18).len(), 6);
        assert_eq!(panels(150, 18).len(), 6);
        assert_eq!(panels(80, 28).len(), 6);
        // The standard 80x24 window has room for all but the process list.
        assert_eq!(panels(80, 22).len(), 5);
    }

    #[test]
    fn low_windows_drop_the_least_important_first() {
        let shown: Vec<Panel> = panels(80, 18).into_iter().map(|(p, _)| p).collect();
        assert_eq!(shown, Panel::ALL[..4]);
    }

    #[test]
    fn columns_are_filled_without_overlap() {
        for w in [60, 99, 100, 149, 150, 240] {
            for h in 18..80 {
                let shown = panels(w, h);
                for (i, (_, a)) in shown.iter().enumerate() {
                    assert!(a.bottom() <= h + 1 && a.right() <= w);
                    assert!(shown[i + 1..].iter().all(|(_, b)| !a.intersects(*b)));
                }
                assert!(shown.iter().any(|(_, a)| a.bottom() == h + 1));
            }
        }
    }
}
