//! The command interface on Windows: a named pipe instead of a socket file. Claimed in
//! this process (no window); runs under Wine in the dev container (AGENTS.md).

#![cfg(windows)]

use std::path::PathBuf;
use std::sync::{Arc, Barrier};

use ez_soundboard::ipc::{self, Claim};
use ez_soundboard::Command;

/// A pipe of the test's own, so tests running side by side don't meet.
fn pipe(name: &str) -> PathBuf {
    PathBuf::from(format!(r"\\.\pipe\ezsb-test-{name}-{}", std::process::id()))
}

#[test]
fn the_pipe_is_named_after_the_user() {
    let path = ipc::socket_path().unwrap();
    let user = std::env::var("USERNAME").unwrap();
    assert_eq!(
        path,
        PathBuf::from(format!(r"\\.\pipe\ez-soundboard-{user}"))
    );
    assert_eq!(
        ipc::pipe_path(r"DOMAIN\Kim"),
        PathBuf::from(r"\\.\pipe\ez-soundboard-DOMAIN_Kim")
    );
}

#[test]
fn a_second_claim_reaches_the_first_and_its_commands_are_answered() {
    let path = pipe("second");
    let Claim::Ours(server) = ipc::claim(&path).unwrap() else {
        panic!("nobody else runs here");
    };
    server
        .spawn(|command: &Command| Ok(format!("ran {}", command.line())))
        .unwrap();

    let Claim::Running(stream) = ipc::claim(&path).unwrap() else {
        panic!("the first claim holds the pipe");
    };
    assert_eq!(
        ipc::ask(stream, &Command::Show).unwrap(),
        Ok("ran show".into())
    );
    assert_eq!(
        ipc::send(&path, &Command::Status).unwrap(),
        Ok("ran status".into())
    );
}

#[test]
fn the_pipe_belongs_to_this_user_and_admits_only_them() {
    let path = pipe("own");
    let Claim::Ours(server) = ipc::claim(&path).unwrap() else {
        panic!("nobody else runs here");
    };
    server.spawn(|_: &Command| Ok(String::new())).unwrap();
    let Claim::Running(stream) = ipc::claim(&path).unwrap() else {
        panic!("the first claim holds the pipe");
    };
    let sid = ipc::current_user_sid().unwrap();
    assert!(sid.starts_with("S-1-"), "{sid}");
    // Owner: this user; access list: protected, one entry, all access, this user. Windows
    // shows all access as the pipe's own (FA), Wine as it was given (GA). Accounts are
    // compared as SIDs: well-known ones come back in short form (`O:SY`, `O:BA`).
    let security = ipc::pipe_security(&stream).unwrap();
    let (owner, access) = security
        .strip_prefix("O:")
        .and_then(|rest| rest.split_once("D:"))
        .unwrap_or_else(|| panic!("{security}"));
    assert!(same_account(owner, &sid), "{security}");
    let trustee = ["P(A;;FA;;;", "P(A;;GA;;;"]
        .iter()
        .find_map(|entry| access.strip_prefix(entry)?.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{security}"));
    assert!(same_account(trustee, &sid), "{security}");
}

/// Whether two SID strings (full `S-1-…` or short form like `SY`) name the same account.
fn same_account(a: &str, b: &str) -> bool {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
    use windows_sys::Win32::Security::EqualSid;

    let sid = |text: &str| {
        let text = widestring::U16CString::from_str(text).unwrap();
        let mut sid = std::ptr::null_mut();
        // SAFETY: a valid string in, a SID LocalAlloc'd out on success.
        let ok = unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) };
        assert_ne!(
            ok,
            0,
            "{}: {}",
            text.display(),
            std::io::Error::last_os_error()
        );
        sid
    };
    let (a, b) = (sid(a), sid(b));
    // SAFETY: both valid SIDs from ConvertStringSidToSidW, each freed once.
    unsafe {
        let same = EqualSid(a, b) != 0;
        LocalFree(a);
        LocalFree(b);
        same
    }
}

/// The comparison the test above relies on: an owner in short form is the same account
/// as its full SID, and not another.
#[test]
fn accounts_in_short_form_match_their_full_sid() {
    assert!(same_account("SY", "S-1-5-18"));
    assert!(same_account("BA", "S-1-5-32-544"));
    assert!(!same_account("SY", "S-1-1-0"));
}

/// Another local user can make the pipe of this user's name first (pipe names are the
/// whole machine's). Its pipe is not ours: no command goes to it.
#[test]
fn a_pipe_another_user_made_is_refused() {
    use interprocess::local_socket::traits::ListenerExt as _;
    use interprocess::local_socket::{GenericFilePath, ListenerOptions, ToFsName};
    use interprocess::os::windows::local_socket::ListenerOptionsExt;
    use interprocess::os::windows::security_descriptor::SecurityDescriptor;

    let path = pipe("squat");
    // Owned by Everyone (S-1-1-0), open to everyone: as a squatter would make it.
    let sddl = widestring::U16CString::from_str("O:S-1-1-0D:(A;;GA;;;S-1-1-0)").unwrap();
    let listener = ListenerOptions::new()
        .name(path.as_path().to_fs_name::<GenericFilePath>().unwrap())
        .security_descriptor(SecurityDescriptor::deserialize(&sddl).unwrap())
        .create_sync()
        .unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::mem::forget(stream);
        }
    });
    match ipc::send(&path, &Command::Status) {
        Err(ipc::SendError::Io(e)) => {
            assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}")
        }
        other => panic!("sent to another user's pipe: {other:?}"),
    }
    match ipc::claim(&path) {
        Err(e) => assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}"),
        Ok(_) => panic!("claimed through another user's pipe"),
    }
}

#[test]
fn without_an_instance_a_command_finds_none_and_the_pipe_can_be_claimed() {
    let path = pipe("none");
    assert!(matches!(
        ipc::send(&path, &Command::Status),
        Err(ipc::SendError::NotRunning)
    ));
    let Claim::Ours(server) = ipc::claim(&path).unwrap() else {
        panic!("nobody else runs here");
    };
    // An instance that ends takes its pipe with it: the next start claims it again.
    drop(server);
    ipc::release(&path);
    assert!(matches!(ipc::claim(&path).unwrap(), Claim::Ours(_)));
}

/// Windows refuses a second first instance of a pipe (FILE_FLAG_FIRST_PIPE_INSTANCE); Wine
/// lets both through, so this one needs real Windows. The dev image sets `WINEPREFIX`.
#[test]
fn two_claims_at_once_make_one_instance() {
    if std::env::var_os("WINEPREFIX").is_some() {
        eprintln!("skipped under Wine: it lets two first instances of a pipe through");
        return;
    }
    for round in 0..50 {
        // A pipe per round: the winner keeps answering, as an instance does.
        let path = pipe(&format!("race{round}"));
        let start = Arc::new(Barrier::new(2));
        let threads: Vec<_> = (0..2)
            .map(|_| {
                let (start, path) = (start.clone(), path.clone());
                std::thread::spawn(move || {
                    start.wait();
                    match ipc::claim(&path).unwrap() {
                        // An instance answers at once (Wine connects a client only to a
                        // pipe that is waiting for one).
                        Claim::Ours(server) => {
                            server.spawn(|_: &Command| Ok(String::new())).unwrap();
                            true
                        }
                        Claim::Running(_) => false,
                    }
                })
            })
            .collect();
        let ours = threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|&ours| ours)
            .count();
        assert_eq!(ours, 1, "round {round}");
    }
}
