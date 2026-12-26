//! The command line.

use crate::app::{Panel, Scheme};

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    /// The panel to show in full from the start.
    pub view: Option<Panel>,
    pub scheme: Scheme,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Run(Options),
    Help,
    Version,
}

/// Values can follow after a space or an equals sign.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Action, String> {
    let mut args = args.into_iter();
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let (name, attached) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        match name {
            "-h" | "--help" if attached.is_none() => return Ok(Action::Help),
            "-V" | "--version" if attached.is_none() => return Ok(Action::Version),
            "--view" => {
                let value = attached.or_else(|| args.next()).unwrap_or_default();
                options.view = Some(find(name, &value, &Panel::ALL, |p, v| {
                    v == p.name() || v == p.key().to_ascii_lowercase().to_string()
                })?);
            }
            "--color" => {
                let value = attached.or_else(|| args.next()).unwrap_or_default();
                options.scheme = find(name, &value, &Scheme::ALL, |s, v| v == s.name())?;
            }
            _ => return Err(format!("unknown argument '{arg}'")),
        }
    }
    Ok(Action::Run(options))
}

fn find<T: Copy>(
    option: &str,
    value: &str,
    all: &[T],
    matches: impl Fn(T, &str) -> bool,
) -> Result<T, String> {
    let wanted = value.to_lowercase();
    if wanted.is_empty() {
        return Err(format!("{option} needs a value"));
    }
    all.iter()
        .copied()
        .find(|item| matches(*item, &wanted))
        .ok_or_else(|| format!("unknown value '{value}' for {option}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(line: &str) -> Result<Action, String> {
        parse(line.split_whitespace().map(str::to_owned))
    }

    fn options(view: Option<Panel>, scheme: Scheme) -> Result<Action, String> {
        Ok(Action::Run(Options { view, scheme }))
    }

    #[test]
    fn view_and_color_can_be_chosen() {
        assert_eq!(run(""), options(None, Scheme::Green));
        let expected = options(Some(Panel::Log), Scheme::Blue);
        assert_eq!(run("--view log --color blue"), expected);
        assert_eq!(run("--color=BLUE --view=7"), expected);
        let expected = options(Some(Panel::Temperatures), Scheme::Green);
        assert_eq!(run("--view t"), expected);
    }

    #[test]
    fn every_name_is_accepted_and_explained() {
        for panel in Panel::ALL {
            let line = format!("--view {}", panel.name());
            assert_eq!(run(&line), options(Some(panel), Scheme::Green));
            assert!(crate::HELP.contains(panel.name()), "{}", panel.name());
        }
        for scheme in Scheme::ALL {
            let line = format!("--color {}", scheme.name());
            assert_eq!(run(&line), options(None, scheme));
            assert!(crate::HELP.contains(scheme.name()), "{}", scheme.name());
        }
    }

    #[test]
    fn mistakes_are_reported() {
        for line in ["--view", "--view=", "--view disk", "--color red", "log"] {
            assert!(run(line).is_err(), "{line}");
        }
        assert_eq!(run("--color blue --help"), Ok(Action::Help));
    }
}
