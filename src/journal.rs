//! Follows the systemd journal and looks for failed services, by way of systemd's own tools.

use std::{
    collections::HashSet,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Local};
use serde_json::Value;

use crate::app::Message;

const FIELDS: &str = "--output-fields=MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_COMM";
/// Everything but the audit log, which can drown the rest with several lines per started
/// program. journalctl can only choose what to include.
const SOURCES: [&str; 5] = [
    "_TRANSPORT=driver",
    "_TRANSPORT=journal",
    "_TRANSPORT=kernel",
    "_TRANSPORT=stdout",
    "_TRANSPORT=syslog",
];
const CHECK_SERVICES: Duration = Duration::from_secs(10);
/// Syslog priority of a warning. Lower numbers are worse.
pub const WARNING: u8 = 4;
pub const ERROR: u8 = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub time: DateTime<Local>,
    pub priority: u8,
    pub source: String,
    pub text: String,
    /// When the screen starts to type this line. `None` shows it at once.
    pub typed_from: Option<Instant>,
}

/// Ends journalctl when the program ends.
pub struct Follower(Option<Child>);

impl Drop for Follower {
    fn drop(&mut self) {
        if let Some(child) = &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn journalctl(args: &[&str]) -> Command {
    let mut command = Command::new("journalctl");
    command
        .args(["--boot", "--output=json", FIELDS])
        .args(args)
        .args(SOURCES)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

pub fn follow(tx: Sender<Message>) -> Follower {
    let child = journalctl(&["--follow", "--lines=500"])
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        let _ = tx.send(Message::LogEnded);
        return Follower(None);
    };
    let output = child.stdout.take();
    thread::spawn(move || {
        // Warnings are rare, so the latest ones are fetched from further back.
        let older = journalctl(&["--lines=200", "--priority=warning"]).output();
        let older = older.map(|o| o.stdout).unwrap_or_default();
        let mut listed = HashSet::new();
        for (cursor, line) in String::from_utf8_lossy(&older).lines().filter_map(parse) {
            listed.insert(cursor);
            if tx.send(Message::OldWarning(line)).is_err() {
                return;
            }
        }
        for record in output
            .into_iter()
            .flat_map(|o| BufReader::new(o).split(b'\n'))
        {
            let Ok(record) = record else { break };
            if let Some((cursor, line)) = parse(&String::from_utf8_lossy(&record)) {
                let listed = listed.contains(&cursor);
                if tx.send(Message::Log { line, listed }).is_err() {
                    return;
                }
            }
        }
        let _ = tx.send(Message::LogEnded);
    });
    Follower(Some(child))
}

/// Reports failed services of the system and of the user, over and over.
pub fn watch_services(tx: Sender<Message>) {
    thread::spawn(move || {
        while tx.send(Message::Failed(failed_services())).is_ok() {
            thread::sleep(CHECK_SERVICES);
        }
    });
}

/// `None` if systemd did not answer. Without a user session only the system is checked.
fn failed_services() -> Option<Vec<String>> {
    let list = |scope: &str| {
        let output = Command::new("systemctl")
            .args([scope, "list-units", "--failed", "--plain", "--no-legend"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| unit_names(&String::from_utf8_lossy(&output.stdout)))
    };
    let mut failed = list("--system")?;
    failed.extend(list("--user").unwrap_or_default());
    Some(failed)
}

fn unit_names(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

/// The record's cursor, which identifies it, and its contents. Empty messages give `None`.
fn parse(record: &str) -> Option<(String, LogLine)> {
    let record: Value = serde_json::from_str(record).ok()?;
    let get = |key: &str| text(record.get(key)?);
    let micros = get("__REALTIME_TIMESTAMP")?.parse().ok()?;
    let line = LogLine {
        time: DateTime::from_timestamp_micros(micros)?.with_timezone(&Local),
        priority: get("PRIORITY").and_then(|p| p.parse().ok()).unwrap_or(6),
        source: get("SYSLOG_IDENTIFIER")
            .or_else(|| get("_COMM"))
            .unwrap_or_default(),
        text: first_line(&get("MESSAGE")?)?,
        typed_from: None,
    };
    Some((get("__CURSOR")?, line))
}

/// journalctl writes text that is not plain UTF-8 as a list of bytes.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Array(bytes) => {
            let bytes: Option<Vec<u8>> = bytes
                .iter()
                .map(|b| b.as_u64().and_then(|b| b.try_into().ok()))
                .collect();
            Some(String::from_utf8_lossy(&bytes?).into_owned())
        }
        _ => None,
    }
}

/// The first line with any text, without terminal color codes and control characters.
fn first_line(message: &str) -> Option<String> {
    let mut plain = String::new();
    let mut chars = message.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.next_if_eq(&'[').is_some() {
                // The code ends with the first character from @ to ~.
                chars.by_ref().find(|c| ('@'..='~').contains(c));
            }
        } else if c == '\n' {
            plain.push(c);
        } else if c == '\t' {
            plain.push(' ');
        } else if !c.is_control() {
            plain.push(c);
        }
    }
    plain
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_parsed() {
        let record = r#"{"__CURSOR":"a","__REALTIME_TIMESTAMP":"1000000","PRIORITY":"3",
            "_COMM":"sh","MESSAGE":"\n  disk failed\nmore"}"#;
        let (cursor, line) = parse(record).unwrap();
        assert_eq!(cursor, "a");
        assert_eq!(line.time.timestamp(), 1);
        assert_eq!((line.priority, line.source.as_str()), (3, "sh"));
        assert_eq!(line.text, "disk failed");
    }

    #[test]
    fn records_without_text_are_skipped() {
        for message in ["null", "\"\"", "\" \\n \""] {
            let record =
                format!(r#"{{"__CURSOR":"a","__REALTIME_TIMESTAMP":"1","MESSAGE":{message}}}"#);
            assert_eq!(parse(&record), None, "{message}");
        }
        assert_eq!(parse("not json"), None);
    }

    #[test]
    fn byte_lists_and_color_codes_become_text() {
        let bytes = serde_json::json!([27, 91, 51, 49, 109, 111, 107, 27, 91, 48, 109]);
        assert_eq!(first_line(&text(&bytes).unwrap()).as_deref(), Some("ok"));
        assert_eq!(first_line("a\tb\u{7}").as_deref(), Some("a b"));
    }

    #[test]
    fn unit_names_come_first() {
        let list = "a.service loaded failed failed Something\nb.mount loaded failed failed X\n";
        assert_eq!(unit_names(list), ["a.service", "b.mount"]);
    }
}
