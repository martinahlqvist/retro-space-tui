//! Everything the interface needs to know between two frames.

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use chrono::{DateTime, Local};

use crate::{
    collect::{Process, Snapshot},
    connections::Connections,
    journal::{LogLine, WARNING},
};

/// Two samples per character cell, enough for a graph 500 cells wide.
const HISTORY: usize = 1000;
const LOG_LINES: usize = 500;
/// Characters per second when a new log line is typed.
const TYPING_SPEED: f64 = 60.0;
/// If the typing falls this far behind the log, all lines are shown at once.
const TYPING_LAG: Duration = Duration::from_secs(4);
const SWEEP_SECONDS: f64 = 6.0;
/// Readings older than this are reported as lost instead of shown as current.
const STALE: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Processor,
    Graphics,
    Memory,
    Network,
    Storage,
    Processes,
    Log,
    Connections,
    Interfaces,
    Temperatures,
}

impl Panel {
    pub const ALL: [Panel; 10] = [
        Panel::Processor,
        Panel::Graphics,
        Panel::Memory,
        Panel::Network,
        Panel::Storage,
        Panel::Processes,
        Panel::Log,
        Panel::Connections,
        Panel::Interfaces,
        Panel::Temperatures,
    ];

    /// The key that shows the panel in full: its place in the list, or a letter after 9.
    pub fn key(self) -> char {
        match self {
            Panel::Temperatures => 'T',
            _ => char::from(b'1' + self as u8),
        }
    }

    /// The name on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Panel::Processor => "processor",
            Panel::Graphics => "graphics",
            Panel::Memory => "memory",
            Panel::Network => "network",
            Panel::Storage => "storage",
            Panel::Processes => "processes",
            Panel::Log => "log",
            Panel::Connections => "connections",
            Panel::Interfaces => "interfaces",
            Panel::Temperatures => "temperatures",
        }
    }
}

/// The color of the phosphor.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scheme {
    #[default]
    Green,
    Blue,
    Amber,
}

impl Scheme {
    pub const ALL: [Scheme; 3] = [Scheme::Green, Scheme::Blue, Scheme::Amber];

    /// The name on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Scheme::Green => "green",
            Scheme::Blue => "blue",
            Scheme::Amber => "amber",
        }
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum Level {
    #[default]
    Normal,
    Caution,
    Warning,
}

impl Level {
    /// `limits` is the start of caution and the start of warning.
    pub fn of(value: f64, limits: (f64, f64)) -> Self {
        if value >= limits.1 {
            Level::Warning
        } else if value >= limits.0 {
            Level::Caution
        } else {
            Level::Normal
        }
    }
}

pub const CPU_TEMP: (f64, f64) = (80.0, 90.0);
pub const GPU_TEMP: (f64, f64) = (80.0, 87.0);
pub const BOARD_TEMP: (f64, f64) = (60.0, 70.0);
pub const MEM_TEMP: (f64, f64) = (75.0, 85.0);
pub const DISK_TEMP: (f64, f64) = (70.0, 80.0);
pub const MEM_USED: (f64, f64) = (85.0, 95.0);
pub const DISK_USED: (f64, f64) = (85.0, 95.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Load,
    Memory,
}

/// News from the threads that collect.
pub enum Message {
    Sample(Box<Snapshot>),
    /// A warning or error from before the lines that `Log` starts with.
    OldWarning(LogLine),
    /// `listed` is true if the line has already come as an `OldWarning`.
    Log {
        line: LogLine,
        listed: bool,
    },
    LogEnded,
    Connections(Connections),
    /// Names of failed services, `None` if they could not be read.
    Failed(Option<Vec<String>>),
}

pub struct Alarm {
    pub level: Level,
    pub panel: Panel,
    pub text: String,
}

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f64>,
    /// Load of each thread, in the order of `Cpu::threads`.
    pub threads: Vec<VecDeque<f64>>,
    pub gpu: VecDeque<f64>,
    pub mem: VecDeque<f64>,
    pub rx: VecDeque<f64>,
    pub tx: VecDeque<f64>,
    pub read: VecDeque<f64>,
    pub write: VecDeque<f64>,
    /// Received and sent per interface.
    pub interfaces: HashMap<String, (VecDeque<f64>, VecDeque<f64>)>,
}

pub struct App {
    pub now: Option<Snapshot>,
    pub history: History,
    pub alarms: Vec<Alarm>,
    pub samples: u64,
    pub log: VecDeque<LogLine>,
    /// Kept apart from `log`, where ordinary messages soon push them out.
    pub warnings: VecDeque<LogLine>,
    pub only_warnings: bool,
    pub log_ended: bool,
    pub failed: Option<Vec<String>>,
    pub connections: Option<Connections>,
    pub focus: Option<Panel>,
    pub sort: Sort,
    pub blinking: bool,
    pub scheme: Scheme,
    pub quit: bool,
    started: Instant,
    last_sample: Instant,
    last_log: Instant,
    /// Lines from before this time are history and are not typed.
    opened: DateTime<Local>,
    typing_until: Instant,
}

impl App {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            now: None,
            history: History::default(),
            alarms: Vec::new(),
            samples: 0,
            log: VecDeque::new(),
            warnings: VecDeque::new(),
            only_warnings: false,
            log_ended: false,
            failed: None,
            connections: None,
            focus: None,
            sort: Sort::Load,
            blinking: true,
            scheme: Scheme::default(),
            quit: false,
            started: now,
            last_sample: now,
            last_log: now,
            opened: Local::now(),
            typing_until: now,
        }
    }

    pub fn handle(&mut self, message: Message) {
        match message {
            Message::Sample(s) => self.update(*s),
            Message::OldWarning(line) => push(&mut self.warnings, line, LOG_LINES),
            Message::Log { mut line, listed } => {
                if line.time >= self.opened {
                    self.schedule(&mut line);
                }
                if line.priority <= WARNING && !listed {
                    push(&mut self.warnings, line.clone(), LOG_LINES);
                }
                push(&mut self.log, line, LOG_LINES);
                self.last_log = Instant::now();
            }
            Message::LogEnded => self.log_ended = true,
            Message::Connections(c) => self.connections = Some(c),
            Message::Failed(failed) => {
                self.failed = failed;
                self.refresh_alarms();
            }
        }
    }

    /// Lets the line be typed when those before it are done.
    fn schedule(&mut self, line: &mut LogLine) {
        let now = Instant::now();
        let start = self.typing_until.max(now);
        if start - now > TYPING_LAG {
            let lines = self.log.iter_mut().chain(&mut self.warnings);
            lines.for_each(|l| l.typed_from = None);
            self.typing_until = now;
            return;
        }
        line.typed_from = Some(start);
        // Time and source take about 30 columns, and few screens show more than 170.
        let length = (30 + line.text.chars().count()).min(170);
        self.typing_until = start + Duration::from_secs_f64(length as f64 / TYPING_SPEED);
    }

    /// True while a line is being typed, which takes more frames per second.
    pub fn typing(&self) -> bool {
        self.blinking && Instant::now() < self.typing_until
    }

    /// How many columns of the line have been typed. `None` if its turn has not come.
    pub fn typed(&self, line: &LogLine) -> Option<u16> {
        match line.typed_from.filter(|_| self.blinking) {
            None => Some(u16::MAX),
            Some(start) => {
                let elapsed = Instant::now().checked_duration_since(start)?;
                Some((elapsed.as_secs_f64() * TYPING_SPEED) as u16)
            }
        }
    }

    fn refresh_alarms(&mut self) {
        self.alarms = self.now.as_ref().map(alarms).unwrap_or_default();
        self.alarms
            .extend(self.failed.iter().flatten().map(|name| Alarm {
                level: Level::Caution,
                panel: Panel::Log,
                text: format!("SERVICE FAILED: {name}"),
            }));
    }

    /// True for a moment after each new line in the log.
    pub fn log_active(&self) -> bool {
        self.last_log.elapsed() < Duration::from_secs(1)
    }

    pub fn update(&mut self, mut s: Snapshot) {
        sort(&mut s.processes, self.sort);
        let h = &mut self.history;
        let push = |series: &mut VecDeque<f64>, value| push(series, value, HISTORY);
        push(&mut h.cpu, s.cpu.load);
        h.threads.resize_with(s.cpu.threads.len(), VecDeque::new);
        for (series, thread) in h.threads.iter_mut().zip(&s.cpu.threads) {
            push(series, thread.load);
        }
        push(
            &mut h.gpu,
            s.gpu.as_ref().and_then(|g| g.load).unwrap_or(0.0),
        );
        push(
            &mut h.mem,
            percent(s.mem.total - s.mem.available, s.mem.total),
        );
        push(&mut h.rx, s.net().map_or(0.0, |n| n.rx));
        push(&mut h.tx, s.net().map_or(0.0, |n| n.tx));
        push(&mut h.read, s.storage.read);
        push(&mut h.write, s.storage.write);
        h.interfaces
            .retain(|name, _| s.interfaces.iter().any(|i| i.name == *name));
        for i in &s.interfaces {
            let (rx, tx) = h.interfaces.entry(i.name.clone()).or_default();
            push(rx, i.rx);
            push(tx, i.tx);
        }
        self.samples += 1;
        self.last_sample = Instant::now();
        self.now = Some(s);
        self.refresh_alarms();
    }

    pub fn toggle_sort(&mut self) {
        self.sort = match self.sort {
            Sort::Load => Sort::Memory,
            Sort::Memory => Sort::Load,
        };
        if let Some(now) = &mut self.now {
            sort(&mut now.processes, self.sort);
        }
    }

    pub fn stale(&self) -> bool {
        self.last_sample.elapsed() > STALE
    }

    pub fn level(&self) -> Level {
        self.alarms
            .iter()
            .map(|a| a.level)
            .max()
            .unwrap_or_default()
    }

    pub fn panel_level(&self, panel: Panel) -> Level {
        self.alarms
            .iter()
            .filter(|a| a.panel == panel)
            .map(|a| a.level)
            .max()
            .unwrap_or_default()
    }

    /// Alternates once per half second. Always lit when blinking is turned off.
    pub fn blink(&self) -> bool {
        !self.blinking || (self.started.elapsed().as_millis() / 500).is_multiple_of(2)
    }

    /// Where the radar beam points, as part of a turn. It stands still with the other lights.
    pub fn sweep(&self) -> Option<f64> {
        self.blinking
            .then(|| (self.started.elapsed().as_secs_f64() / SWEEP_SECONDS).fract())
    }

    /// Twice as fast, for activity lamps.
    pub fn flicker(&self) -> bool {
        !self.blinking || (self.started.elapsed().as_millis() / 250).is_multiple_of(2)
    }

    /// The alarm to show right now; several alarms take turns.
    pub fn current_alarm(&self) -> Option<&Alarm> {
        let turn = self.started.elapsed().as_secs() as usize / 3;
        self.alarms.get(turn % self.alarms.len().max(1))
    }
}

/// Highest first. Idle processes all have load 0 and are then ordered by memory.
fn sort(list: &mut [Process], by: Sort) {
    list.sort_by(|a, b| {
        let load = b.load.total_cmp(&a.load);
        let mem = b.mem.cmp(&a.mem);
        match by {
            Sort::Load => load.then(mem),
            Sort::Memory => mem.then(load),
        }
        .then(a.pid.cmp(&b.pid))
    });
}

fn push<T>(series: &mut VecDeque<T>, value: T, limit: usize) {
    if series.len() == limit {
        series.pop_front();
    }
    series.push_back(value);
}

pub fn percent(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 / whole as f64 * 100.0
    }
}

fn alarms(s: &Snapshot) -> Vec<Alarm> {
    let mut found = Vec::new();
    let mut check = |panel, what: &str, value: f64, limits, unit: &str| {
        let level = Level::of(value, limits);
        if level > Level::Normal {
            found.push(Alarm {
                level,
                panel,
                text: format!("{what} {value:.0} {unit}"),
            });
        }
    };
    if let Some(t) = s.cpu.temp {
        check(Panel::Processor, "PROCESSOR TEMPERATURE", t, CPU_TEMP, "°C");
    }
    if let Some(t) = s.gpu.as_ref().and_then(|g| g.temp) {
        check(Panel::Graphics, "GRAPHICS TEMPERATURE", t, GPU_TEMP, "°C");
    }
    if let Some(t) = s.host.temp {
        let what = "MOTHERBOARD TEMPERATURE";
        check(Panel::Temperatures, what, t, BOARD_TEMP, "°C");
    }
    let used = percent(s.mem.total - s.mem.available, s.mem.total);
    check(Panel::Memory, "MAIN MEMORY IN USE", used, MEM_USED, "%");
    if let Some(t) = s.mem.temp {
        check(Panel::Memory, "MEMORY TEMPERATURE", t, MEM_TEMP, "°C");
    }
    for drive in &s.storage.drives {
        if let Some(t) = drive.temp {
            let what = format!("{} TEMPERATURE", drive.name.to_uppercase());
            check(Panel::Storage, &what, t, DISK_TEMP, "°C");
        }
    }
    for fs in &s.storage.filesystems {
        let what = format!("STORAGE {} FULL TO", fs.mount);
        check(
            Panel::Storage,
            &what,
            percent(fs.used, fs.total),
            DISK_USED,
            "%",
        );
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{Cpu, Mem, Thread};

    #[test]
    fn levels_start_at_their_limit() {
        assert_eq!(Level::of(79.9, CPU_TEMP), Level::Normal);
        assert_eq!(Level::of(80.0, CPU_TEMP), Level::Caution);
        assert_eq!(Level::of(90.0, CPU_TEMP), Level::Warning);
    }

    #[test]
    fn the_worst_alarm_sets_the_status() {
        let mut app = App::new();
        app.update(Snapshot {
            cpu: Cpu {
                temp: Some(92.0),
                ..Cpu::default()
            },
            mem: Mem {
                total: 100,
                available: 10,
                ..Mem::default()
            },
            ..Snapshot::default()
        });
        assert_eq!(app.alarms.len(), 2);
        assert_eq!(app.level(), Level::Warning);
        assert_eq!(app.panel_level(Panel::Memory), Level::Caution);
        assert_eq!(app.panel_level(Panel::Storage), Level::Normal);
    }

    #[test]
    fn thread_history_drops_the_oldest_samples() {
        let mut app = App::new();
        for i in 0..HISTORY + 5 {
            let thread = |load| Thread { load, mhz: None };
            app.update(Snapshot {
                cpu: Cpu {
                    threads: vec![thread(i as f64), thread(0.0)],
                    ..Cpu::default()
                },
                ..Snapshot::default()
            });
        }
        let threads = &app.history.threads;
        assert_eq!(threads.len(), 2);
        assert!(threads.iter().all(|t| t.len() == HISTORY));
        assert_eq!(threads[0].front(), Some(&5.0));
        assert_eq!(threads[0].back(), Some(&((HISTORY + 4) as f64)));
    }

    #[test]
    fn processes_are_sorted_by_the_chosen_column() {
        let process = |pid, load, mem| Process {
            pid,
            load,
            mem,
            ..Process::default()
        };
        let mut app = App::new();
        app.update(Snapshot {
            processes: vec![process(1, 0.0, 5), process(2, 0.0, 9), process(3, 2.0, 1)],
            ..Snapshot::default()
        });
        let pids = |app: &App| -> Vec<u32> {
            let list = &app.now.as_ref().unwrap().processes;
            list.iter().map(|p| p.pid).collect()
        };
        assert_eq!(pids(&app), [3, 2, 1]);
        app.toggle_sort();
        assert_eq!(pids(&app), [2, 1, 3]);
    }

    fn line(priority: u8) -> LogLine {
        LogLine {
            time: chrono::Local::now(),
            priority,
            source: "test".into(),
            text: priority.to_string(),
            typed_from: None,
        }
    }

    #[test]
    fn warnings_outlive_ordinary_messages() {
        let mut app = App::new();
        app.handle(Message::OldWarning(line(3)));
        for (priority, listed) in [(3, true), (4, false), (5, false)] {
            let line = line(priority);
            app.handle(Message::Log { line, listed });
        }
        assert_eq!(app.log.len(), 3);
        for _ in 0..LOG_LINES {
            let line = line(6);
            app.handle(Message::Log {
                line,
                listed: false,
            });
        }
        let kept: Vec<u8> = app.warnings.iter().map(|l| l.priority).collect();
        assert_eq!(kept, [3, 4]);
        assert!(app.log.iter().all(|l| l.priority == 6));
        assert_eq!(app.level(), Level::Normal, "log lines alone raise no alarm");
    }

    #[test]
    fn new_lines_are_typed_one_after_the_other() {
        let mut app = App::new();
        let mut old = line(6);
        old.time = app.opened - chrono::TimeDelta::seconds(1);
        for line in [old, line(6), line(6)] {
            app.handle(Message::Log {
                line,
                listed: false,
            });
        }
        assert_eq!(app.typed(&app.log[0]), Some(u16::MAX));
        assert!(app.typed(&app.log[1]).unwrap() < 30);
        assert_eq!(app.typed(&app.log[2]), None);
        assert!(app.typing());
        app.blinking = false;
        assert!(!app.typing());
        assert_eq!(app.typed(&app.log[2]), Some(u16::MAX));
    }

    #[test]
    fn typing_never_falls_far_behind() {
        let mut app = App::new();
        for _ in 0..100 {
            let line = line(4);
            app.handle(Message::Log {
                line,
                listed: false,
            });
            assert!(app.typing_until <= Instant::now() + TYPING_LAG + Duration::from_secs(1));
        }
        // The flood ended the typing of all but the last few lines.
        let waiting = |lines: &VecDeque<LogLine>| {
            let lines = lines.iter();
            lines.filter(|l| l.typed_from.is_some()).count()
        };
        assert!(waiting(&app.log) < 12 && waiting(&app.warnings) < 12);
    }

    #[test]
    fn failed_services_raise_an_alarm_until_they_are_gone() {
        let mut app = App::new();
        app.update(Snapshot::default());
        app.handle(Message::Failed(Some(vec!["a.service".into()])));
        app.update(Snapshot::default());
        assert_eq!(app.panel_level(Panel::Log), Level::Caution);
        assert_eq!(app.alarms[0].text, "SERVICE FAILED: a.service");
        app.handle(Message::Failed(Some(vec![])));
        assert_eq!(app.level(), Level::Normal);
    }

    #[test]
    fn history_does_not_grow_forever() {
        let mut series = VecDeque::new();
        (0..HISTORY + 5).for_each(|i| push(&mut series, i as f64, HISTORY));
        assert_eq!(series.len(), HISTORY);
        assert_eq!(series[0], 5.0);
    }
}
