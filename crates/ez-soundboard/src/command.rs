//! The commands a second launch sends to the running instance, one line each:
//! `play <name|id>`, `stop <name|id>`, `stop-all`, `list`, `show`, `status`, `quit`,
//! `default-mic on|off`.
//!
//! A sound's id is `<tab>:<sound>`, both counted from 0 in the order `list` prints them
//! (e.g. `0:3`). A name is a sound's button text; names may repeat across tabs, and the
//! first match wins (an exact match first, then one that differs only in case).

use std::borrow::Borrow;

use ezsb_core::{Sound, Tab};

/// Longest command line accepted, in bytes (newline included).
pub const MAX_LINE: usize = 4096;

/// One command for the running instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Play the sound with this name or id.
    Play(String),
    /// Stop every playing instance of the sound with this name or id.
    Stop(String),
    /// Stop everything.
    StopAll,
    /// Print the tabs and their sounds with ids.
    List,
    /// Bring the window forward.
    Show,
    /// Print what is playing.
    Status,
    /// Close the window and end the app, as the window's close button does.
    Quit,
    /// Turn the "virtual mic as the default microphone" option on or off (and save it).
    DefaultMic(bool),
}

impl Command {
    /// Reads one command line (without its newline), e.g. `play air horn`.
    pub fn parse(line: &str) -> Result<Command, String> {
        let line = line.trim();
        let (verb, target) = match line.split_once(char::is_whitespace) {
            Some((verb, rest)) => (verb, rest.trim()),
            None => (line, ""),
        };
        let needs_target = |make: fn(String) -> Command| {
            if target.is_empty() {
                Err(format!("{verb} needs a sound name or id"))
            } else {
                Ok(make(target.to_string()))
            }
        };
        let no_target = |command: Command| {
            if target.is_empty() {
                Ok(command)
            } else {
                Err(format!("{verb} takes no argument"))
            }
        };
        match verb {
            "play" => needs_target(Command::Play),
            "stop" => needs_target(Command::Stop),
            "stop-all" => no_target(Command::StopAll),
            "list" => no_target(Command::List),
            "show" => no_target(Command::Show),
            "status" => no_target(Command::Status),
            "quit" => no_target(Command::Quit),
            "default-mic" => match target {
                "on" => Ok(Command::DefaultMic(true)),
                "off" => Ok(Command::DefaultMic(false)),
                _ => Err("default-mic takes on or off".into()),
            },
            "" => Err("empty command".into()),
            other => Err(format!("unknown command '{other}'")),
        }
    }

    /// Reads a command from command-line words, e.g. `["play", "air horn"]`.
    pub fn from_args(words: &[String]) -> Result<Command, String> {
        if words.iter().any(|w| w.contains(['\n', '\r'])) {
            return Err("a command can't contain a line break".into());
        }
        Command::parse(&words.join(" "))
    }

    /// The line sent over the socket (without its newline).
    pub fn line(&self) -> String {
        match self {
            Command::Play(target) => format!("play {target}"),
            Command::Stop(target) => format!("stop {target}"),
            Command::StopAll => "stop-all".into(),
            Command::List => "list".into(),
            Command::Show => "show".into(),
            Command::Status => "status".into(),
            Command::Quit => "quit".into(),
            Command::DefaultMic(on) => format!("default-mic {}", if *on { "on" } else { "off" }),
        }
    }
}

/// Where a sound sits: its tab's index and its index in that tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundId {
    /// The tab, counted from 0.
    pub tab: usize,
    /// The sound in its tab, counted from 0.
    pub sound: usize,
}

impl std::fmt::Display for SoundId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.tab, self.sound)
    }
}

/// Every sound in `tabs` with its id, in `list` order.
pub fn sounds<T: Borrow<Tab>>(tabs: &[T]) -> impl Iterator<Item = (SoundId, &Sound)> {
    tabs.iter().enumerate().flat_map(|(t, tab)| {
        tab.borrow()
            .sounds
            .iter()
            .enumerate()
            .map(move |(s, sound)| (SoundId { tab: t, sound: s }, sound))
    })
}

/// The sound `target` names: an id `<tab>:<sound>`, else the first exact name match,
/// else the first match ignoring case.
pub fn find<'a, T: Borrow<Tab>>(tabs: &'a [T], target: &str) -> Option<(SoundId, &'a Sound)> {
    if let Some((t, s)) = target.split_once(':') {
        if let (Ok(tab), Ok(sound)) = (t.parse::<usize>(), s.parse::<usize>()) {
            if let Some(found) = tabs.get(tab).and_then(|x| x.borrow().sounds.get(sound)) {
                return Some((SoundId { tab, sound }, found));
            }
        }
    }
    sounds(tabs)
        .find(|(_, s)| s.name == target)
        .or_else(|| sounds(tabs).find(|(_, s)| s.name.to_lowercase() == target.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    #[test]
    fn every_command_reads_back_from_its_line() {
        for command in [
            Command::Play("air horn".into()),
            Command::Stop("0:3".into()),
            Command::StopAll,
            Command::List,
            Command::Show,
            Command::Status,
            Command::Quit,
            Command::DefaultMic(true),
            Command::DefaultMic(false),
        ] {
            assert_eq!(Command::parse(&command.line()), Ok(command));
        }
    }

    #[test]
    fn default_mic_takes_on_or_off() {
        assert_eq!(
            Command::parse("default-mic on"),
            Ok(Command::DefaultMic(true))
        );
        assert_eq!(
            Command::parse("default-mic  off "),
            Ok(Command::DefaultMic(false))
        );
        assert!(Command::parse("default-mic").is_err());
        assert!(Command::parse("default-mic maybe").is_err());
        assert!(Command::parse("quit now").is_err());
    }

    #[test]
    fn words_join_into_a_name() {
        assert_eq!(
            Command::from_args(&words("play air horn")),
            Ok(Command::Play("air horn".into()))
        );
        assert_eq!(
            Command::from_args(&["play".into(), "air horn".into()]),
            Ok(Command::Play("air horn".into()))
        );
        assert_eq!(Command::from_args(&words("stop-all")), Ok(Command::StopAll));
    }

    #[test]
    fn bad_commands_are_refused() {
        assert!(Command::parse("").is_err());
        assert!(Command::parse("play").is_err());
        assert!(Command::parse("stop  ").is_err());
        assert!(Command::parse("list everything").is_err());
        assert!(Command::parse("dance").is_err());
        assert!(Command::from_args(&["play".into(), "a\nlist".into()]).is_err());
    }

    fn tab(name: &str, sounds: &[&str]) -> Tab {
        Tab {
            name: name.into(),
            path: PathBuf::from(name),
            sort: Default::default(),
            sounds: sounds
                .iter()
                .map(|s| Sound {
                    name: s.to_string(),
                    path: PathBuf::from(format!("{name}/{s}.wav")),
                    modified: None,
                })
                .collect(),
        }
    }

    #[test]
    fn find_takes_ids_then_names_then_names_in_any_case() {
        let tabs = [
            tab("a", &["Beep", "chime"]),
            tab("b", &["beep", "horn", "1:0"]),
        ];
        let id = |t: &str| find(&tabs, t).map(|(id, s)| (id.to_string(), s.path.clone()));
        assert_eq!(id("1:1"), Some(("1:1".into(), "b/horn.wav".into())));
        assert_eq!(id("beep"), Some(("1:0".into(), "b/beep.wav".into())));
        assert_eq!(id("Beep"), Some(("0:0".into(), "a/Beep.wav".into())));
        assert_eq!(id("HORN"), Some(("1:1".into(), "b/horn.wav".into())));
        assert_eq!(id("CHIME"), Some(("0:1".into(), "a/chime.wav".into())));
        // An id out of range is read as a name.
        assert_eq!(id("7:0"), None);
        assert_eq!(id("nothing"), None);
    }

    #[test]
    fn sounds_are_listed_tab_by_tab() {
        let tabs = [tab("a", &["x"]), tab("b", &["y", "z"])];
        let ids: Vec<String> = sounds(&tabs).map(|(id, _)| id.to_string()).collect();
        assert_eq!(ids, ["0:0", "1:0", "1:1"]);
    }
}
