//! Decides which panels fit and where. Panels are dropped, never squeezed until unreadable.

use ratatui::layout::{Constraint, Layout, Rect};

use crate::app::Panel;

/// Below this size only the gauges are shown, without frames.
const FRAMED: (u16, u16) = (60, 20);
const TWO_COLUMNS: u16 = 100;
const THREE_COLUMNS: u16 = 150;
/// Height between header and footer from which several columns also show the log.
const LOG_FROM: u16 = 34;
/// Below this two columns leave the connections out, they would crowd the graphs.
const RADAR_FROM: u16 = 48;
/// Height from which the processor panel makes way for the temperatures below it.
const TEMPERATURES_FROM: u16 = 12;
const LOG_HEIGHT: (u16, u16) = (7, 20);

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
        Panel::Log => (6, 4),
        Panel::Connections => (8, 6),
        Panel::Interfaces => (5, 4),
        Panel::Temperatures => (4, 0),
    }
}

/// `width` is the terminal's width, `body` the area between header and footer.
/// `second` is the panel in second place, which depends on the machine: graphics, all
/// interfaces, or nothing, and then the others share its space.
pub fn arrange(width: u16, body: Rect, second: Option<Panel>) -> Vec<(Panel, Rect)> {
    use Panel::*;
    let radar_from = if second.is_some() {
        RADAR_FROM
    } else {
        RADAR_FROM - 8
    };
    // Within a column the most important panel comes first and is dropped last.
    let columns: &[&[Panel]] = if width >= THREE_COLUMNS {
        &[
            &[Processor, Processes],
            &[Graphics, Memory, Storage],
            &[Network, Connections],
        ]
    } else if width >= TWO_COLUMNS && body.height >= radar_from {
        &[
            &[Processor, Memory, Processes],
            &[Graphics, Network, Storage, Connections],
        ]
    } else if width >= TWO_COLUMNS {
        &[
            &[Processor, Memory, Processes],
            &[Graphics, Network, Storage],
        ]
    } else {
        &[&[
            Processor,
            Graphics,
            Memory,
            Network,
            Storage,
            Processes,
            Log,
            Connections,
        ]]
    };
    let mut areas = Layout::horizontal(columns.iter().map(|_| Constraint::Fill(1)))
        .spacing(1)
        .split(body)
        .to_vec();
    // The log needs width. It takes the bottom of the last two columns when there is height
    // to spare, which leaves the processes next to it at full height with three columns.
    let height = (body.height * 3 / 10).clamp(LOG_HEIGHT.0, LOG_HEIGHT.1);
    let log = (columns.len() > 1 && body.height >= LOG_FROM).then(|| {
        let wide = &mut areas[columns.len() - 2..];
        wide.iter_mut().for_each(|a| a.height -= height);
        Rect {
            y: wide[0].bottom(),
            width: wide[1].right() - wide[0].x,
            height,
            ..wide[0]
        }
    });
    columns
        .iter()
        .zip(areas)
        .flat_map(|(panels, area)| {
            let present = panels.iter().filter_map(|p| match p {
                Graphics => second,
                other => Some(*other),
            });
            stack(&present.collect::<Vec<_>>(), area)
        })
        .flat_map(with_temperatures)
        .chain(log.map(|area| (Log, area)))
        .collect()
}

/// The temperatures have no place of their own in the columns, but borrow from the processor.
fn with_temperatures((panel, area): (Panel, Rect)) -> Vec<(Panel, Rect)> {
    if panel != Panel::Processor || area.height < TEMPERATURES_FROM {
        return vec![(panel, area)];
    }
    let height = area.height - size(Panel::Temperatures).0;
    let below = Rect {
        y: area.y + height,
        height: area.height - height,
        ..area
    };
    vec![
        (panel, Rect { height, ..area }),
        (Panel::Temperatures, below),
    ]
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
        arrange(w, Rect::new(0, 1, w, h), Some(Panel::Graphics))
    }

    #[test]
    fn everything_fits_from_two_columns_up() {
        assert_eq!(panels(100, 18).len(), 6);
        assert_eq!(panels(150, 18).len(), 7);
        assert_eq!(panels(80, 28).len(), 6);
        for (w, h, count) in [
            (80, 34, 7),
            (100, 34, 7),
            (80, 42, 8),
            (100, 48, 9),
            (150, 34, 9),
            (240, 70, 9),
        ] {
            assert_eq!(panels(w, h).len(), count, "{w}x{h}");
        }
        // The standard 80x24 window has room for all but the process list.
        assert_eq!(panels(80, 22).len(), 5);
    }

    #[test]
    fn without_graphics_the_others_fill_the_space() {
        for (w, h) in [(80, 37), (100, 40), (150, 34)] {
            let shown = arrange(w, Rect::new(0, 1, w, h), None);
            let own_place = shown.iter().filter(|(p, _)| *p != Panel::Temperatures);
            assert_eq!(own_place.count(), 7, "{w}x{h}");
            assert!(shown.iter().all(|(p, _)| *p != Panel::Graphics));
            assert!(shown.iter().any(|(_, a)| a.right() == w && a.y == 1));
        }
    }

    #[test]
    fn interfaces_can_take_the_place_of_graphics() {
        let body = Rect::new(0, 1, 160, 42);
        let with = |second| arrange(160, body, Some(second));
        let place = |list: Vec<(Panel, Rect)>, panel| list.into_iter().find(|(p, _)| *p == panel);
        let interfaces = place(with(Panel::Interfaces), Panel::Interfaces).unwrap().1;
        let graphics = place(with(Panel::Graphics), Panel::Graphics).unwrap().1;
        assert_eq!((interfaces.x, interfaces.y), (graphics.x, graphics.y));
        assert!(place(with(Panel::Interfaces), Panel::Graphics).is_none());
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
