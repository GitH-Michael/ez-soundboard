//! The install's steps on Windows: files, the registry, the running copy.

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant};

use widestring::U16CString;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ,
};

use super::{
    register_steps, run_command, same_path, shell_link, start_steps, uninstall_command,
    uninstall_steps, Found, Paths, Step, LAUNCHED, NAME, PUBLISHER, RUN_KEY, UNINSTALL_KEY,
    VERSION,
};
use crate::ipc::{self, SendError};
use crate::Command;

/// Starts a process with no console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn paths() -> Option<Paths> {
    Paths::from_env(|name| std::env::var(name).ok())
}

fn wide(s: &str) -> U16CString {
    U16CString::from_str_truncate(s)
}

/// Sets the string `value` of HKCU\`key` (made when missing).
fn set_string(key: &str, value: &str, data: &str) -> Result<(), String> {
    let data = wide(data);
    let bytes = (data.len() + 1) * 2;
    // SAFETY: the strings are NUL-terminated and live through the call; `bytes` is the
    // data's size with its NUL.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            REG_SZ,
            data.as_ptr().cast(),
            bytes as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("can't write {key}\\{value} (error {status})"))
    }
}

/// Sets the number `value` of HKCU\`key` (made when missing).
fn set_number(key: &str, value: &str, data: u32) -> Result<(), String> {
    // SAFETY: the strings are NUL-terminated and live through the call; the data is 4 bytes.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            REG_DWORD,
            (&data as *const u32).cast(),
            4,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("can't write {key}\\{value} (error {status})"))
    }
}

/// The string `value` of HKCU\`key`, if there is one.
fn get_string(key: &str, value: &str) -> Option<String> {
    let mut buf = vec![0u16; 512];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: `buf` holds `bytes` bytes; the strings are NUL-terminated.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let units = (bytes as usize / 2).min(buf.len());
    let text = String::from_utf16_lossy(&buf[..units]);
    Some(text.trim_end_matches('\0').to_string())
}

/// Removes the value `value` of HKCU\`key`; one that isn't there is fine.
fn remove_value(key: &str, value: &str) {
    // SAFETY: NUL-terminated strings that live through the call.
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(value).as_ptr()) };
}

/// Removes HKCU\`key` with all it holds; one that isn't there is fine.
fn remove_key(key: &str) {
    // SAFETY: a NUL-terminated string that lives through the call.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
    // The emptied key itself, should RegDeleteTreeW have left it.
    // SAFETY: as above.
    unsafe { RegDeleteKeyExW(HKEY_CURRENT_USER, wide(key).as_ptr(), 0, 0) };
}

/// What is installed at `paths`.
fn found(paths: &Paths) -> Found {
    if !paths.exe.exists() {
        Found::Nothing
    } else {
        match get_string(UNINSTALL_KEY, "DisplayVersion") {
            Some(v) => Found::Version(v),
            None => Found::Unregistered,
        }
    }
}

/// Asks the running ez-soundboard to quit and waits (up to 10 s) until its pipe is gone.
fn stop_running() {
    let Ok(pipe) = ipc::socket_path() else {
        return;
    };
    if matches!(ipc::send(&pipe, &Command::Quit), Err(SendError::NotRunning)) {
        return;
    }
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if matches!(
            ipc::send(&pipe, &Command::Status),
            Err(SendError::NotRunning)
        ) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Copies this exe over the installed one, trying again for a few seconds while the copy
/// that just quit still holds its file.
fn copy_exe(here: &Path, paths: &Paths) -> Result<(), String> {
    std::fs::create_dir_all(paths.folder()).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        match std::fs::copy(here, &paths.exe) {
            Ok(_) => return Ok(()),
            Err(_) if Instant::now() < until => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Whether `here` is the installed copy: the same path as written, or once both are
/// resolved (short 8.3 names, links).
fn is_installed(here: &Path, paths: &Paths) -> bool {
    same_path(here, &paths.exe)
        || matches!(
            (std::fs::canonicalize(here), std::fs::canonicalize(&paths.exe)),
            (Ok(a), Ok(b)) if same_path(&a, &b)
        )
}

pub fn start(argv: &[String]) -> bool {
    let (Some(paths), Ok(here)) = (paths(), std::env::current_exe()) else {
        return false;
    };
    let launched = std::env::var_os(LAUNCHED).is_some() || is_installed(&here, &paths);
    let steps = start_steps(&here, &paths.exe, &found(&paths), VERSION, launched);
    for step in steps {
        match step {
            Step::StopInstalled => stop_running(),
            Step::CopyExe => {
                if let Err(e) = copy_exe(&here, &paths) {
                    eprintln!(
                        "ez-soundboard: can't install to {}: {e}",
                        paths.exe.display()
                    );
                    // A copy there already takes over; with none, this one runs as it is.
                    if !paths.exe.exists() {
                        return false;
                    }
                }
            }
            Step::Launch => {
                let launch = std::process::Command::new(&paths.exe)
                    .args(argv)
                    .env(LAUNCHED, "1")
                    .spawn();
                return match launch {
                    Ok(_) => true,
                    Err(e) => {
                        eprintln!("ez-soundboard: can't start {}: {e}", paths.exe.display());
                        false
                    }
                };
            }
            _ => {}
        }
    }
    false
}

/// Does one of the installed copy's own steps.
fn apply(step: Step, paths: &Paths) -> Result<(), String> {
    let exe = paths.exe.display().to_string();
    match step {
        Step::Shortcut => {
            if let Some(folder) = paths.shortcut.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            std::fs::write(&paths.shortcut, shell_link(&paths.exe, &paths.folder()))
                .map_err(|e| format!("can't write the shortcut: {e}"))
        }
        Step::UninstallEntry => {
            let k = UNINSTALL_KEY;
            set_string(k, "DisplayName", NAME)?;
            set_string(k, "DisplayVersion", VERSION)?;
            set_string(k, "Publisher", PUBLISHER)?;
            set_string(k, "DisplayIcon", &format!("{exe},0"))?;
            set_string(k, "InstallLocation", &paths.folder().display().to_string())?;
            set_string(k, "UninstallString", &uninstall_command(&paths.exe))?;
            set_string(k, "QuietUninstallString", &uninstall_command(&paths.exe))?;
            set_number(k, "NoModify", 1)?;
            set_number(k, "NoRepair", 1)
        }
        Step::RunEntry => set_string(RUN_KEY, NAME, &run_command(&paths.exe)),
        Step::RemoveRunEntry => {
            remove_value(RUN_KEY, NAME);
            Ok(())
        }
        Step::RemoveShortcut => match std::fs::remove_file(&paths.shortcut) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
        Step::RemoveUninstallEntry => {
            remove_key(UNINSTALL_KEY);
            Ok(())
        }
        Step::RemoveExe => {
            // A running exe can't remove its own file: a hidden cmd does it once this
            // run has ended.
            let line = format!(
                "/c ping -n 3 127.0.0.1 >nul & del /f /q \"{exe}\" & rmdir \"{}\"",
                paths.folder().display()
            );
            std::process::Command::new("cmd.exe")
                .raw_arg(line)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("can't remove {exe}: {e}"))
        }
        Step::StopInstalled => {
            stop_running();
            Ok(())
        }
        Step::CopyExe | Step::Launch => Ok(()),
    }
}

pub fn register(start_with_windows: bool) {
    let (Some(paths), Ok(here)) = (paths(), std::env::current_exe()) else {
        return;
    };
    if !is_installed(&here, &paths) {
        return;
    }
    for step in register_steps(start_with_windows) {
        if let Err(e) = apply(step, &paths) {
            eprintln!("ez-soundboard: {e}");
        }
    }
}

pub fn set_start_with_windows(on: bool) {
    let Some(paths) = paths() else {
        return;
    };
    let step = if on {
        if !paths.exe.exists() {
            return;
        }
        Step::RunEntry
    } else {
        Step::RemoveRunEntry
    };
    if let Err(e) = apply(step, &paths) {
        eprintln!("ez-soundboard: {e}");
    }
}

pub fn uninstall() -> i32 {
    let Some(paths) = paths() else {
        eprintln!("ez-soundboard: no LOCALAPPDATA or APPDATA");
        return 1;
    };
    let mut code = 0;
    for step in uninstall_steps() {
        if let Err(e) = apply(step, &paths) {
            eprintln!("ez-soundboard: {e}");
            code = 1;
        }
    }
    code
}
