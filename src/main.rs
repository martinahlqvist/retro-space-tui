mod app;
mod args;
mod collect;
mod connections;
mod journal;
mod ui;

use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use app::{App, Message, Panel};
use args::Action;
use collect::Collector;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

const SAMPLE: Duration = Duration::from_secs(1);
/// Redraw interval, half the period of the fastest lamp.
const FRAME: Duration = Duration::from_millis(125);
/// While a log line is typed, about one character per frame.
const TYPING_FRAME: Duration = Duration::from_millis(20);

const HELP: &str = "\
System monitor with the look of a 1970s science fiction terminal.

Usage: retro-space-tui [--view PANEL] [--color COLOR]
       retro-space-tui [--help | --version]

Options:
  --view    start with one panel in full, given by its key or its name:
            processor, graphics, memory, network, storage, processes,
            log, connections, interfaces or temperatures
  --color   green (default), blue or amber

Keys:
  1-9, t    show one panel in full (same key again: back)
  0, Esc    show all panels
  s         sort processes by load or by memory
  l         log: all messages or only warnings and errors
  c         next color: green, blue, amber
  b         blinking and other motion on or off
  q         quit";

fn main() -> std::io::Result<()> {
    let options = match args::parse(std::env::args().skip(1)) {
        Ok(Action::Run(options)) => options,
        Ok(Action::Help) => {
            println!("{HELP}");
            return Ok(());
        }
        Ok(Action::Version) => {
            println!("retro-space-tui {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Err(problem) => {
            eprintln!("retro-space-tui: {problem}, see --help");
            std::process::exit(2);
        }
    };

    // Collecting runs on its own thread so that a slow driver never freezes the screen.
    let (tx, rx) = mpsc::channel();
    let _follower = journal::follow(tx.clone());
    journal::watch_services(tx.clone());
    connections::watch(tx.clone());
    thread::spawn(move || {
        let mut collector = Collector::new();
        // A short first interval gives real rates almost at once.
        thread::sleep(Duration::from_millis(250));
        while tx
            .send(Message::Sample(Box::new(collector.sample())))
            .is_ok()
        {
            thread::sleep(SAMPLE);
        }
    });

    ratatui::run(|terminal| {
        let mut app = App::new();
        app.focus = options.view;
        app.scheme = options.scheme;
        while !app.quit {
            rx.try_iter().for_each(|m| app.handle(m));
            terminal.draw(|frame| ui::draw(frame, &app))?;
            let next = Instant::now() + if app.typing() { TYPING_FRAME } else { FRAME };
            while event::poll(next.saturating_duration_since(Instant::now()))? {
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        on_key(&mut app, key);
                        break;
                    }
                    Event::Resize(..) => break,
                    _ => {}
                }
            }
        }
        Ok(())
    })
}

fn on_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => app.quit = true,
        KeyCode::Char('q' | 'Q') => app.quit = true,
        KeyCode::Char('s' | 'S') => app.toggle_sort(),
        KeyCode::Char('l' | 'L') => app.only_warnings = !app.only_warnings,
        KeyCode::Char('c' | 'C') => app.scheme = app.scheme.next(),
        KeyCode::Char('b' | 'B') => app.blinking = !app.blinking,
        KeyCode::Char('0') | KeyCode::Esc => app.focus = None,
        KeyCode::Char(c) => {
            if let Some(panel) = Panel::ALL
                .into_iter()
                .find(|p| c.to_ascii_uppercase() == p.key())
            {
                app.focus = (app.focus != Some(panel)).then_some(panel);
            }
        }
        _ => {}
    }
}
