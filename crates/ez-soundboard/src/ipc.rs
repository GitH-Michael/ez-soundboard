//! The local socket that keeps ez-soundboard to one instance and carries commands to it.
//!
//! The socket is `$XDG_RUNTIME_DIR/ez-soundboard.sock`; on Windows a named pipe,
//! `\\.\pipe\ez-soundboard-<user>`, that refuses clients from other machines and
//! other users.
//! A client writes one command line; the instance answers `ok` or `error` on the first
//! line, then the reply text, and closes the connection. No network socket is ever opened.

#[cfg(not(windows))]
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{GenericFilePath, ListenerOptions, Name, Stream};

use crate::command::{Command, MAX_LINE};

#[cfg(windows)]
mod pipe_owner;
#[cfg(windows)]
pub use pipe_owner::{current_user_sid, pipe_security};

/// Connects to the instance at `path`. On Windows only to a pipe this user owns: another
/// user may have made one of the same name first.
fn connect(path: &Path) -> io::Result<Stream> {
    let stream = Stream::connect(name(path)?)?;
    #[cfg(windows)]
    pipe_owner::ensure_ours(&stream)?;
    Ok(stream)
}

/// The options of a new socket at `path`. On Windows its pipe is owned by this user and
/// open to them alone.
fn listener_options(path: &Path) -> io::Result<ListenerOptions<'_>> {
    let options = ListenerOptions::new().name(name(path)?).reclaim_name(false);
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        options.security_descriptor(pipe_owner::pipe_descriptor()?)
    };
    Ok(options)
}

/// How long the instance waits for a client's command line.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a client waits for the reply.
const REPLY_TIMEOUT: Duration = Duration::from_secs(15);
/// How many clients are served at once; one more is told to try again.
const MAX_CLIENTS: usize = 16;

/// The instance's reply to one command: the text, or why it failed.
pub type Reply = Result<String, String>;

/// Where the socket lives: `$XDG_RUNTIME_DIR/ez-soundboard.sock`, else a folder only this
/// user owns in the temporary folder (see [`socket_path_for`]). On Windows the user's pipe
/// (see [`pipe_path`]).
#[cfg(not(windows))]
pub fn socket_path() -> io::Result<PathBuf> {
    socket_path_for(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        &std::env::temp_dir(),
    )
}

#[cfg(windows)]
pub fn socket_path() -> io::Result<PathBuf> {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    Ok(pipe_path(&user))
}

/// The named pipe of `user`. Pipe names are the whole machine's, so each user who is
/// logged in gets one of their own. A `\` (as in `DOMAIN\user`) can't be in the name.
pub fn pipe_path(user: &str) -> PathBuf {
    PathBuf::from(format!(
        r"\\.\pipe\ez-soundboard-{}",
        user.replace('\\', "_")
    ))
}

/// The socket in `runtime_dir` (`XDG_RUNTIME_DIR`: the user's own, made by the system), or,
/// when that is unset or relative, in `<temp>/ez-soundboard-<uid>/`. That folder is made
/// 0700; one that is already there must be a real folder of this user (else it is refused:
/// another user could listen there), and is closed to others if it was open.
pub fn socket_path_for(runtime_dir: Option<PathBuf>, temp: &Path) -> io::Result<PathBuf> {
    match runtime_dir {
        Some(dir) if dir.is_absolute() => Ok(dir.join("ez-soundboard.sock")),
        _ => private_dir(temp).map(|dir| dir.join("ez-soundboard.sock")),
    }
}

#[cfg(target_os = "linux")]
fn private_dir(temp: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let uid = std::fs::metadata("/proc/self")?.uid();
    let dir = temp.join(format!("ez-soundboard-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    // Not followed if it is a link. In a shared temporary folder (sticky, as /tmp is) only
    // its owner can move or replace it, so what is checked here stays.
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} isn't a folder",
            dir.display()
        )));
    }
    if meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} belongs to another user", dir.display()),
        ));
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

#[cfg(not(target_os = "linux"))]
fn private_dir(temp: &Path) -> io::Result<PathBuf> {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "user".into());
    let dir = temp.join(format!("ez-soundboard-{user}"));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn name(path: &Path) -> io::Result<Name<'_>> {
    path.to_fs_name::<GenericFilePath>()
}

/// The result of trying to become the instance.
pub enum Claim {
    /// Another instance answers on the socket: here is a connection to it.
    Running(Stream),
    /// The socket is ours: this process is the instance.
    Ours(Server),
}

/// The bound socket of the instance, not yet accepting.
pub struct Server {
    listener: LocalSocketListener,
}

/// Becomes the instance at `path`, unless a running one answers there. A socket file left
/// by a crashed instance (nobody answers) is removed and replaced. When two start at once,
/// one binds and the other connects to it: they take turns on a lock file next to the
/// socket, so neither can remove the other's fresh socket as stale.
///
/// On Windows a pipe goes with the process that made it, so none is ever stale, and only
/// one process can make it (the other's try fails): no lock is needed.
#[cfg(not(windows))]
pub fn claim(path: &Path) -> io::Result<Claim> {
    let lock = open_lock(&path.with_extension("lock"))?;
    // Held for a moment by whoever is claiming; the system frees it if that one dies.
    lock.lock()?;
    claim_locked(path)
}

#[cfg(windows)]
pub fn claim(path: &Path) -> io::Result<Claim> {
    claim_locked(path)
}

#[cfg(not(windows))]
fn open_lock(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn claim_locked(path: &Path) -> io::Result<Claim> {
    let mut last = None;
    for _ in 0..3 {
        match connect(path) {
            Ok(stream) => return Ok(Claim::Running(stream)),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                // A file nobody listens on: a crashed instance left it.
                let _ = std::fs::remove_file(path);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        match listener_options(path)?.create_sync() {
            Ok(listener) => {
                restrict(path)?;
                return Ok(Claim::Ours(Server { listener }));
            }
            // Someone bound it between our connect and bind: connect to them. (Windows
            // refuses a second first instance of a pipe as access denied.)
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => last = Some(e),
            #[cfg(windows)]
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("can't claim the socket")))
}

#[cfg(unix)]
fn restrict(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// Removes the socket file when the instance ends, so the next start doesn't see it. A
/// pipe (Windows) is gone already.
pub fn release(path: &Path) {
    #[cfg(not(windows))]
    let _ = std::fs::remove_file(path);
    #[cfg(windows)]
    let _ = path;
}

/// Sets how long a read on `stream` may wait. Windows' pipes take no timeout: there a read
/// waits until the other end answers or goes.
fn recv_timeout(stream: &Stream, timeout: Duration) -> io::Result<()> {
    match stream.set_recv_timeout(Some(timeout)) {
        Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::Unsupported => Ok(()),
        set => set,
    }
}

/// Why a command couldn't be sent.
#[derive(Debug)]
pub enum SendError {
    /// No instance answers.
    NotRunning,
    /// The instance answered wrongly or not in time.
    Io(io::Error),
}

/// Sends `command` to the instance at `path` and returns its reply.
pub fn send(path: &Path, command: &Command) -> Result<Reply, SendError> {
    let stream = match connect(path) {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(SendError::NotRunning)
        }
        Err(e) => return Err(SendError::Io(e)),
    };
    ask(stream, command).map_err(SendError::Io)
}

/// Sends `command` over a connection to the instance and returns its reply.
pub fn ask(mut stream: Stream, command: &Command) -> io::Result<Reply> {
    recv_timeout(&stream, REPLY_TIMEOUT)?;
    // A busy instance refuses without reading the line, and may close before it is sent:
    // its refusal is still there to read.
    let sent = stream
        .write_all(format!("{}\n", command.line()).as_bytes())
        .and_then(|()| stream.flush());
    if let Err(e) = sent {
        if e.kind() != io::ErrorKind::BrokenPipe {
            return Err(e);
        }
    }
    let mut bytes = Vec::new();
    match stream.read_to_end(&mut bytes) {
        Ok(_) => {}
        // Closing with our line unread resets the connection after its reply.
        Err(e) if e.kind() == io::ErrorKind::ConnectionReset && !bytes.is_empty() => {}
        Err(e) => return Err(e),
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let (status, body) = text.split_once('\n').unwrap_or((text.as_str(), ""));
    let body = body.strip_suffix('\n').unwrap_or(body).to_string();
    match status {
        "ok" => Ok(Ok(body)),
        "error" => Ok(Err(body)),
        // It was starting and stopped again (e.g. a folder it couldn't read).
        "" => Err(io::Error::new(
            io::ErrorKind::ConnectionAborted,
            "it closed without answering",
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the running ez-soundboard answered something unexpected",
        )),
    }
}

impl Server {
    /// Starts accepting on a thread that blocks in `accept` (no timer). Each connection is
    /// served on a thread of its own, so a client that is slow to send its line holds up
    /// no other; `handler` runs each command there and its reply goes back.
    pub fn spawn(
        self,
        handler: impl Fn(&Command) -> Reply + Send + Sync + 'static,
    ) -> io::Result<()> {
        let handler = Arc::new(handler);
        let clients = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new()
            .name("ezsb-socket".into())
            .spawn(move || {
                for mut stream in self.listener.incoming().flatten() {
                    if clients.fetch_add(1, Ordering::SeqCst) >= MAX_CLIENTS {
                        clients.fetch_sub(1, Ordering::SeqCst);
                        let _ = stream.write_all(b"error\ntoo many commands at once\n");
                        continue;
                    }
                    let (handler, done) = (handler.clone(), clients.clone());
                    let spawned = std::thread::Builder::new()
                        .name("ezsb-client".into())
                        .spawn(move || {
                            serve_one(stream, &*handler);
                            done.fetch_sub(1, Ordering::SeqCst);
                        });
                    if spawned.is_err() {
                        clients.fetch_sub(1, Ordering::SeqCst);
                    }
                }
            })?;
        Ok(())
    }
}

/// Answers one connection. Bad input gets an error reply, never a panic.
fn serve_one(stream: Stream, handler: &dyn Fn(&Command) -> Reply) {
    if recv_timeout(&stream, READ_TIMEOUT).is_err() {
        return;
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let read = (&mut reader).take(MAX_LINE as u64).read_line(&mut line);
    let reply = match read {
        // Connected and left without a word (a start-up check): nothing to answer.
        Ok(0) => return,
        Ok(_) if !line.ends_with('\n') => Err("command line too long".to_string()),
        Ok(_) => Command::parse(&line).and_then(|command| handler(&command)),
        Err(e) => Err(format!("can't read the command: {e}")),
    };
    let text = match reply {
        Ok(body) => format!("ok\n{body}\n"),
        Err(why) => format!("error\n{why}\n"),
    };
    let _ = reader.get_mut().write_all(text.as_bytes());
}
