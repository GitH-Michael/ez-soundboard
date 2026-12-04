// On Windows the released app opens no console window of its own (a debug build keeps one,
// for its output); `attach_console` gives the command line its output back.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;

use ez_soundboard::ipc::{self, Claim, SendError};
use ez_soundboard::Command;
use ezsb_audio::{DeviceOutput, NullOutput, Output};

const USAGE: &str =
    "Usage: ez-soundboard [--folder <folder>] [--config <file>] [--output default|null] [--tray] [--version | --help] [command]
  --folder <folder>  also show this folder as a tab, for this run only (not saved)
  --config <file>    keep the tabs and settings in this file; default: config.toml in
                     the system's config folder (~/.config/ez-soundboard on Linux)
  --output null      play to nowhere (for measuring); default: the system's audio output
  --tray             start in the tray (with \"Close to tray\" on and a tray icon), as
                     the start with Windows does
Commands, sent to the running ez-soundboard:
  play <name|id>     play a sound (id: <tab>:<sound>, as list prints it)
  stop <name|id>     stop a sound
  stop-all           stop everything
  list               print the tabs and their sounds
  status             print what is playing
  show               bring the window forward (also what a plain second start does)
  quit               close the window and end ez-soundboard
  default-mic on|off make ez-soundboard mic the system's default microphone while it
                     runs, or not (saved)";

enum Action {
    Run {
        folder: Option<PathBuf>,
        config: Option<PathBuf>,
        null_output: bool,
        tray: bool,
        command: Option<Command>,
    },
    Print(String),
}

fn parse(args: &[String]) -> Result<Action, String> {
    let mut folder = None;
    let mut config = None;
    let mut null_output = false;
    let mut tray = false;
    let mut words = args.iter().enumerate();
    while let Some((i, arg)) = words.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                return Ok(Action::Print(format!(
                    "ez-soundboard {}",
                    env!("CARGO_PKG_VERSION")
                )))
            }
            "--help" | "-h" => return Ok(Action::Print(USAGE.into())),
            "--folder" => {
                let value = words.next().ok_or("--folder needs a folder")?.1;
                folder = Some(PathBuf::from(value));
            }
            "--config" => {
                let value = words.next().ok_or("--config needs a file")?.1;
                config = Some(PathBuf::from(value));
            }
            "--output" => match words.next().map(|(_, a)| a.as_str()) {
                Some("default") => null_output = false,
                Some("null") => null_output = true,
                _ => return Err("--output takes default or null".into()),
            },
            "--tray" => tray = true,
            other if other.starts_with('-') => return Err(format!("unknown argument '{other}'")),
            // The first word that isn't a flag starts a command; the rest is its argument.
            _ => {
                return Ok(Action::Run {
                    folder,
                    config,
                    null_output,
                    tray,
                    command: Some(Command::from_args(&args[i..])?),
                })
            }
        }
    }
    Ok(Action::Run {
        folder,
        config,
        null_output,
        tray,
        command: None,
    })
}

/// Started from a terminal, prints there: a windowed app has no console of its own. Output
/// sent to a file or a pipe already has somewhere to go and stays there.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{
        AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    // SAFETY: plain calls with no pointers; a failed attach (no parent console) changes
    // nothing.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    attach_console();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = ez_soundboard::cable_admin::main(&args) {
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    if let Some(code) = ez_soundboard::install::main(&args) {
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    let (folder, config, null_output, tray, command) = match parse(&args) {
        Ok(Action::Print(text)) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        Ok(Action::Run {
            folder,
            config,
            null_output,
            tray,
            command,
        }) => (folder, config, null_output, tray, command),
        Err(e) => {
            eprintln!("ez-soundboard: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let path = match ipc::socket_path() {
        Ok(path) => path,
        Err(e) => {
            eprintln!("ez-soundboard: no safe place for the socket: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(command) = command.filter(|c| *c != Command::Show) {
        return match ipc::send(&path, &command) {
            Ok(reply) => print_reply(reply),
            Err(SendError::NotRunning) => {
                eprintln!("ez-soundboard: ez-soundboard isn't running");
                ExitCode::FAILURE
            }
            Err(SendError::Io(e)) => {
                eprintln!("ez-soundboard: can't reach the running ez-soundboard: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // On Windows, a start from anywhere but the installed copy installs (when needed) and
    // hands over to that copy, which goes on below.
    if ez_soundboard::install::start(&args) {
        return ExitCode::SUCCESS;
    }
    // A plain start or `show`: become the instance, or bring the running one forward.
    let server = match ipc::claim(&path) {
        Ok(Claim::Ours(server)) => server,
        // The sign-in start finds the app running already: it stays as it is.
        Ok(Claim::Running(_)) if tray => return ExitCode::SUCCESS,
        Ok(Claim::Running(stream)) => {
            return match ipc::ask(stream, &Command::Show) {
                Ok(reply) => print_reply(reply),
                Err(e) => {
                    eprintln!("ez-soundboard: can't reach the running ez-soundboard: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        Err(e) => {
            eprintln!(
                "ez-soundboard: can't open the socket {}: {e}",
                path.display()
            );
            return ExitCode::FAILURE;
        }
    };
    let code = run(folder, config, null_output, tray, server);
    ipc::release(&path);
    code
}

fn print_reply(reply: ipc::Reply) -> ExitCode {
    match reply {
        Ok(text) => {
            if !text.is_empty() {
                println!("{text}");
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("ez-soundboard: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(
    folder: Option<PathBuf>,
    config: Option<PathBuf>,
    null_output: bool,
    tray: bool,
    server: ipc::Server,
) -> ExitCode {
    let tab = match folder.map(|f| ezsb_core::scan_folder(&f).map_err(|e| (f, e))) {
        None => None,
        Some(Ok(tab)) => Some(tab),
        Some(Err((f, e))) => {
            eprintln!("ez-soundboard: can't read the folder {}: {e}", f.display());
            return ExitCode::FAILURE;
        }
    };
    let store = config
        .or_else(ezsb_core::config::default_path)
        .map(ezsb_core::ConfigStore::open);
    if let Some(problem) = store.as_ref().and_then(|s| s.problem()) {
        eprintln!("ez-soundboard: {problem}");
    }
    // The installed copy puts its shortcut and entries back, the sign-in start as set.
    ez_soundboard::install::register(store.as_ref().map_or(
        ezsb_core::AudioSettings::default().start_with_windows,
        |s| s.config().settings.start_with_windows,
    ));
    let output: Box<dyn Output> = if null_output {
        Box::new(NullOutput::new(ez_soundboard::NULL_RATE))
    } else {
        Box::new(DeviceOutput::new())
    };
    match ez_soundboard::run(tab, store, output, Some(server), tray) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("ez-soundboard: {e}");
            ExitCode::FAILURE
        }
    }
}
