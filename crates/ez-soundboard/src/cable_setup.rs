//! "Set up the mic" (Windows): a click downloads VB-CABLE's driver pack (VB-Audio's free
//! VBCABLE_Driver_Pack zip) from VB-Audio, checks its pinned SHA256 (`download`, #75), and
//! only then unpacks it to a temp folder and starts the app's own admin step
//! (`cable_admin`) behind one admin prompt: `VBCABLE_Setup_x64.exe -i -h`, then the tidy
//! (#63); Windows needs a restart before the cable shows up. A cable already installed but
//! not tidied gets the tidy alone, from its own button.
//!
//! What the screen shows ([`shows`]) and the unpacking ([`unzip_to`]) are plain code, tested
//! anywhere; starting the setup elevated is Windows only.

use eframe::egui;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Where the driver pack is downloaded from, and its SHA256 in hex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    pub url: String,
    pub sha256: String,
}

impl Pack {
    /// VB-Audio's pack, pinned in `download`.
    pub fn vbcable() -> Pack {
        Pack {
            url: crate::download::VBCABLE_URL.into(),
            sha256: crate::download::VBCABLE_SHA256.into(),
        }
    }
}

/// Where a setup is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Setup {
    #[default]
    Idle,
    /// The pack is downloading: bytes so far, and the size when VB-Audio's server gives one.
    Downloading {
        got: u64,
        total: Option<u64>,
    },
    Running,
    /// The setup finished: Windows needs a restart.
    Done,
    Failed(Failure),
}

/// Why a setup didn't finish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The user turned Windows' admin prompt down.
    Refused,
    /// The pack couldn't be downloaded: no connection, VB-Audio unreachable, an HTTP error.
    Offline,
    /// The downloaded pack isn't the one pinned: VB-Audio changed it.
    Changed,
    /// Anything else, in a few words.
    Other(String),
}

/// What the place for a missing VB-CABLE shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shows {
    /// No download offered (not Windows): the steps and link to VB-Audio's site.
    Link,
    /// The "Set up the mic" button, with what went wrong last time, if anything.
    Button(Option<Failure>),
    /// The pack is downloading: bytes so far, and the size if known.
    Downloading { got: u64, total: Option<u64> },
    /// The setup is running.
    Running,
    /// Restart Windows.
    Restart,
    /// The cable is tidied (#63): its new name shows in call apps.
    Tidied,
}

/// What the place for an untidy cable shows: the tidy button until it is done.
pub(crate) fn tidy_shows(setup: &Setup) -> Shows {
    match setup {
        Setup::Idle => Shows::Button(None),
        Setup::Failed(f) => Shows::Button(Some(f.clone())),
        Setup::Running | Setup::Downloading { .. } => Shows::Running,
        Setup::Done => Shows::Tidied,
    }
}

/// Tidies an installed cable; blocks until it ends.
pub type Tidier = fn() -> Result<(), Failure>;

/// What to show for a missing cable, given whether the app offers to download the pack.
pub(crate) fn shows(offered: bool, setup: &Setup) -> Shows {
    match (offered, setup) {
        (false, _) => Shows::Link,
        (true, Setup::Idle) => Shows::Button(None),
        (true, Setup::Failed(f)) => Shows::Button(Some(f.clone())),
        (true, &Setup::Downloading { got, total }) => Shows::Downloading { got, total },
        (true, Setup::Running) => Shows::Running,
        (true, Setup::Done) => Shows::Restart,
    }
}

/// How far a download is, as the screen says it: a whole percent when the size is known
/// (none: a spinner and the megabytes so far).
pub(crate) fn percent(got: u64, total: Option<u64>) -> Option<u64> {
    total.filter(|&t| t > 0).map(|t| got.min(t) * 100 / t)
}

/// Megabytes, with one decimal, for the download's progress.
pub(crate) fn megabytes(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / 1_000_000.0)
}

/// Runs a setup from the downloaded, checked pack's bytes; blocks until it ends.
pub type Runner = fn(&[u8]) -> Result<(), Failure>;

/// Downloads `pack`, telling `progress` how far it is, and checks its SHA256: nothing comes
/// back unless it matches.
fn get(pack: &Pack, progress: impl FnMut(u64, Option<u64>)) -> Result<Vec<u8>, Failure> {
    let bytes = crate::download::fetch(&pack.url, progress).map_err(|_| Failure::Offline)?;
    if crate::download::matches(&bytes, &pack.sha256) {
        Ok(bytes)
    } else {
        Err(Failure::Changed)
    }
}

/// The button's state: where the pack comes from, how to run it, and where the last click
/// got to.
#[derive(Clone)]
pub(crate) struct CableSetup {
    pack: Option<Pack>,
    runner: Runner,
    state: Arc<Mutex<Setup>>,
    tidier: Tidier,
    tidy_state: Arc<Mutex<Setup>>,
}

impl Default for CableSetup {
    fn default() -> CableSetup {
        // Only Windows uses VB-CABLE; elsewhere a missing cable never shows outside tests.
        CableSetup::with(cfg!(windows).then(Pack::vbcable), run)
    }
}

impl CableSetup {
    /// A setup with another pack and runner (tests).
    pub(crate) fn with(pack: Option<Pack>, runner: Runner) -> CableSetup {
        CableSetup {
            pack,
            runner,
            state: Arc::default(),
            tidier: tidy,
            tidy_state: Arc::default(),
        }
    }

    pub(crate) fn set_tidier(&mut self, tidier: Tidier) {
        self.tidier = tidier;
    }

    pub(crate) fn tidy_shows(&self) -> Shows {
        tidy_shows(&self.tidy_state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Starts the tidy on its own thread; `ctx` repaints when it ends.
    pub(crate) fn start_tidy(&self, ctx: &egui::Context) {
        let tidier = self.tidier;
        start_job(&self.tidy_state, ctx, Setup::Running, tidier);
    }

    pub(crate) fn shows(&self) -> Shows {
        shows(
            self.pack.is_some(),
            &self.state.lock().unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// Starts the download, then the setup, on its own thread; `ctx` repaints as the
    /// download goes and when it ends.
    pub(crate) fn start(&self, ctx: &egui::Context) {
        let Some(pack) = self.pack.clone() else {
            return;
        };
        let (runner, state, repaint) = (self.runner, self.state.clone(), ctx.clone());
        let first = Setup::Downloading {
            got: 0,
            total: None,
        };
        start_job(&self.state, ctx, first, move || {
            let set = |now: Setup| {
                *state.lock().unwrap_or_else(|e| e.into_inner()) = now;
                repaint.request_repaint();
            };
            let bytes = get(&pack, |got, total| set(Setup::Downloading { got, total }))?;
            set(Setup::Running);
            runner(&bytes)
        });
    }
}

/// Runs `job` on its own thread unless one runs already, keeping where it got to in `state`
/// (`first` until the job says otherwise).
fn start_job(
    state: &Arc<Mutex<Setup>>,
    ctx: &egui::Context,
    first: Setup,
    job: impl FnOnce() -> Result<(), Failure> + Send + 'static,
) {
    let mut now = state.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*now, Setup::Running | Setup::Downloading { .. }) {
        return;
    }
    *now = first;
    drop(now);
    let (shared, ctx) = (state.clone(), ctx.clone());
    std::thread::spawn(move || {
        let end = match job() {
            Ok(()) => Setup::Done,
            Err(f) => Setup::Failed(f),
        };
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = end;
        ctx.request_repaint();
    });
}

pub use crate::cable_unzip::unzip_to;

/// Unpacks the pack to a fresh temp folder, runs the admin step (setup, then tidy) there
/// behind one admin prompt, and removes the folder.
fn run(pack: &[u8]) -> Result<(), Failure> {
    let dir = std::env::temp_dir().join(format!("ez-soundboard-vbcable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| Failure::Other(e.to_string()))?;
    let installer = dir.join("VBCABLE_Setup_x64.exe");
    let result = unzip_to(pack, &dir)
        .map_err(Failure::Other)
        .and_then(|()| own_exe())
        .and_then(|exe| {
            elevated(&exe, &crate::cable_admin::args(Some(&installer))).map_err(Failure::from)
        });
    let _ = std::fs::remove_dir_all(&dir);
    result
}

/// Tidies an installed cable through the admin step, alone (#63).
fn tidy() -> Result<(), Failure> {
    let exe = own_exe()?;
    elevated(&exe, &crate::cable_admin::args(None)).map_err(tidy_failure)
}

/// Why the admin step didn't succeed: it didn't run, or it ran and exited with this code.
#[derive(Debug)]
enum Elevated {
    Failed(Failure),
    // Only the Windows `elevated` gets an exit code.
    #[cfg_attr(not(windows), allow(dead_code))]
    Exit(u32),
}

impl From<Elevated> for Failure {
    fn from(e: Elevated) -> Self {
        match e {
            Elevated::Failed(f) => f,
            Elevated::Exit(code) => Failure::Other(format!("exit code {code}")),
        }
    }
}

/// The tidy's own failure code reads as the names not taken; the rest as usual.
fn tidy_failure(e: Elevated) -> Failure {
    match e {
        Elevated::Exit(code) if code == crate::cable_admin::TIDY_FAILED as u32 => {
            Failure::Other("Windows didn't take the new names".into())
        }
        e => e.into(),
    }
}

fn own_exe() -> Result<std::path::PathBuf, Failure> {
    std::env::current_exe().map_err(|e| Failure::Other(e.to_string()))
}

/// Starts `exe args` through Windows' admin prompt and waits for it; exit code 0 is done.
#[cfg(windows)]
fn elevated(exe: &Path, args: &str) -> Result<(), Elevated> {
    use widestring::U16CString;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let wide = |s: &str| {
        U16CString::from_str(s).map_err(|e| Elevated::Failed(Failure::Other(e.to_string())))
    };
    let verb = wide("runas")?;
    let file = wide(&exe.to_string_lossy())?;
    let params = wide(args)?;
    let folder = wide(&exe.parent().unwrap_or(exe).to_string_lossy())?;
    // Microsoft asks for COM (apartment-threaded) on the thread that calls ShellExecuteExW,
    // so the admin prompt's shell extensions load. Undone when `_com` drops.
    let _com = Com::init();
    // SAFETY: the info struct is zeroed and filled with strings that outlive the call; the
    // process handle it returns is waited on and closed here.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.lpDirectory = folder.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut info) == 0 {
            let err = GetLastError();
            return Err(Elevated::Failed(if err == ERROR_CANCELLED {
                Failure::Refused
            } else {
                Failure::Other(format!("Windows error {err}"))
            }));
        }
        if info.hProcess.is_null() {
            return Err(Elevated::Failed(Failure::Other(
                "the setup didn't start".into(),
            )));
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        if code == 0 {
            Ok(())
        } else {
            Err(Elevated::Exit(code))
        }
    }
}

/// COM initialised on this thread for as long as it lives (only if the init succeeded).
#[cfg(windows)]
struct Com(bool);

#[cfg(windows)]
impl Com {
    fn init() -> Self {
        use windows_sys::Win32::System::Com::{
            CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        };
        // SAFETY: plain call; S_OK and S_FALSE (both >= 0) must be balanced by CoUninitialize.
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        Com(hr >= 0)
    }
}

#[cfg(windows)]
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx on this same thread.
            unsafe { windows_sys::Win32::System::Com::CoUninitialize() };
        }
    }
}

#[cfg(not(windows))]
fn elevated(_exe: &Path, _args: &str) -> Result<(), Elevated> {
    Err(Elevated::Failed(Failure::Other("only on Windows".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_tidy_exit_code_reads_as_names_not_taken() {
        let code = crate::cable_admin::TIDY_FAILED as u32;
        assert_eq!(
            tidy_failure(Elevated::Exit(code)),
            Failure::Other("Windows didn't take the new names".into())
        );
        assert_eq!(
            tidy_failure(Elevated::Exit(code + 1)),
            Failure::Other(format!("exit code {}", code + 1))
        );
        assert_eq!(
            tidy_failure(Elevated::Failed(Failure::Refused)),
            Failure::Refused
        );
    }

    #[test]
    fn without_a_download_the_link_shows() {
        assert_eq!(shows(false, &Setup::Idle), Shows::Link);
        assert_eq!(shows(false, &Setup::Done), Shows::Link);
    }

    #[test]
    fn with_a_download_the_button_shows_until_the_setup_is_done() {
        assert_eq!(shows(true, &Setup::Idle), Shows::Button(None));
        let downloading = Setup::Downloading {
            got: 5,
            total: Some(10),
        };
        assert_eq!(
            shows(true, &downloading),
            Shows::Downloading {
                got: 5,
                total: Some(10)
            }
        );
        assert_eq!(shows(true, &Setup::Running), Shows::Running);
        assert_eq!(shows(true, &Setup::Done), Shows::Restart);
        for failure in [
            Failure::Refused,
            Failure::Offline,
            Failure::Changed,
            Failure::Other("x".into()),
        ] {
            assert_eq!(
                shows(true, &Setup::Failed(failure.clone())),
                Shows::Button(Some(failure))
            );
        }
    }

    #[test]
    fn progress_is_a_percent_only_with_a_size() {
        assert_eq!(percent(0, Some(200)), Some(0));
        assert_eq!(percent(150, Some(200)), Some(75));
        assert_eq!(percent(200, Some(200)), Some(100));
        assert_eq!(percent(300, Some(200)), Some(100));
        assert_eq!(percent(150, None), None);
        assert_eq!(percent(150, Some(0)), None);
        assert_eq!(megabytes(1_250_000), "1.2");
        assert_eq!(megabytes(0), "0.0");
    }

    #[test]
    fn the_tidy_button_shows_until_the_tidy_is_done() {
        assert_eq!(tidy_shows(&Setup::Idle), Shows::Button(None));
        assert_eq!(tidy_shows(&Setup::Running), Shows::Running);
        assert_eq!(tidy_shows(&Setup::Done), Shows::Tidied);
        assert_eq!(
            tidy_shows(&Setup::Failed(Failure::Refused)),
            Shows::Button(Some(Failure::Refused))
        );
    }
}
