//! The "Mic setup" panel: plain steps for apps with their own microphone list, what
//! ez-soundboard mic is doing now, and the default-mic option.
//!
//! The option shows on Linux and Windows (`HAS_MIC`, #62): on Windows the virtual mic is
//! VB-CABLE, the default while the app is open. The option's toggle tests run on Linux, the
//! Windows wording's on Windows (Wine), the rest everywhere.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use eframe::egui;
use egui::accesskit::Toggled;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ez_soundboard::App;
use ezsb_audio::virtual_mic::{MicStatus, SharedMicStatus};

#[path = "support/http.rs"]
mod http;
use http::{closed_url, sha256, Server};

const OPTION: &str = "Use ez-soundboard mic as my default microphone";

/// The window (no config, so no welcome screen) on the Mic setup panel, showing `status`.
fn panel(status: MicStatus) -> Harness<'static, App> {
    let status = SharedMicStatus::new(std::sync::Mutex::new(status));
    let app = App::default().with_mic_status(status);
    let mut h = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    h.run();
    h.get_by_label("Mic setup").click();
    h.run();
    h
}

#[test]
#[cfg(not(windows))] // Windows names CABLE Output: on_windows_the_steps_name_cable_output
fn gives_steps_for_discord_games_and_browsers() {
    let h = panel(MicStatus::default());
    h.get_by_label_contains("Voice & Video");
    h.get_by_label_contains("Under Input Device, choose “ez-soundboard mic”");
    h.get_by_label("Games and other apps");
    h.get_by_label("Browsers");
}

#[test]
#[cfg(not(windows))]
fn says_what_the_mic_is_doing_now() {
    let live_default = MicStatus {
        live: true,
        real_mic: Some("Blue Yeti".into()),
        default: true,
        ..MicStatus::default()
    };
    panel(live_default).get_by_label("ez-soundboard mic is your default microphone now.");
    let live = MicStatus {
        live: true,
        ..MicStatus::default()
    };
    panel(live).get_by_label_contains("ez-soundboard mic is ready.");
    panel(MicStatus::default()).get_by_label_contains("ez-soundboard mic isn't running");
}

#[cfg(target_os = "linux")]
#[test]
fn the_option_is_on_the_panel() {
    let mut h = panel(MicStatus::default());
    assert_eq!(
        h.get_by_label(OPTION).accesskit_node().toggled(),
        Some(Toggled::True)
    );
    h.get_by_label(OPTION).click();
    h.run();
    assert!(!h.state().default_mic());
}

/// A missing VB-CABLE where the app offers no download (not Windows; Windows downloads it,
/// tests below): the panel says where to get it and what to choose in calls.
#[test]
#[cfg(not(windows))]
fn explains_where_to_get_vb_cable_when_it_is_missing() {
    let h = panel(MicStatus {
        cable_missing: true,
        ..MicStatus::default()
    });
    h.get_by_label_contains("needs VB-CABLE");
    h.get_by_label("vb-audio.com/Cable");
    h.get_by_label_contains("choose “ez-soundboard mic” as the microphone");
    assert!(h
        .query_by_label_contains("ez-soundboard mic isn't running")
        .is_none());
}

/// The pack the local server stands in for VB-Audio with.
const PACK: &[u8] = b"pack";

/// The panel for a missing cable, downloading the pack from `url` (pinned to SHA256
/// `sha`) and set up by `runner` in place of the admin step.
fn download(url: &str, sha: &str, runner: Runner) -> Harness<'static, App> {
    let status = SharedMicStatus::new(std::sync::Mutex::new(MicStatus {
        cable_missing: true,
        ..MicStatus::default()
    }));
    let app = App::default().with_mic_status(status).with_cable_setup(
        Pack {
            url: url.into(),
            sha256: sha.into(),
        },
        runner,
    );
    let mut h = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    h.run();
    h.get_by_label("Mic setup").click();
    h.run();
    h
}

/// The panel for a missing cable, with a local server serving the pinned pack.
fn bundled(runner: Runner) -> (Harness<'static, App>, Server) {
    let server = Server::new(200, PACK);
    (download(&server.url, &sha256(PACK), runner), server)
}

use ez_soundboard::cable_setup::{Failure, Pack, Runner};

/// Steps `h` until a label containing `text` shows (the setup runs on its own thread).
fn until(h: &mut Harness<'static, App>, text: &str) {
    // One frame at a time: the download's spinner asks for a repaint every frame, so
    // `run()` would never settle and panics past its step limit.
    for _ in 0..1000 {
        h.step();
        if h.query_by_label_contains(text).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no label with {text:?}");
}

#[test]
fn the_app_offers_to_set_up_the_mic_and_credits_vb_audio() {
    let (h, _server) = bundled(|_| Ok(()));
    h.get_by_label("Set up the mic");
    h.get_by_label_contains("VB-CABLE by VB-Audio (vb-cable.com), donationware");
    h.get_by_label("vb-audio.com/Cable");
    assert!(h
        .query_by_label_contains("Right-click VBCABLE_Setup_x64")
        .is_none());
}

/// The Windows mic-setup journey (docs/main-journeys.md): the click downloads the pack,
/// shows how far it is, checks it and hands it to the admin step, then asks for a restart.
#[test]
fn a_click_downloads_the_pack_shows_progress_and_sets_up_the_mic() {
    let body = vec![7u8; 10_000];
    let mut server = Server::holding(&body);
    let mut h = download(&server.url, &sha256(&body), |pack| {
        assert_eq!(pack, vec![7u8; 10_000].as_slice());
        Ok(())
    });
    h.get_by_label("Set up the mic").click();
    until(&mut h, "Downloading VB-CABLE from VB-Audio… 50%");
    assert!(h.query_by_label("Set up the mic").is_none());
    server.release();
    until(&mut h, "Restart Windows to finish setting up the mic.");
    h.get_by_label_contains("choose “ez-soundboard mic” as the microphone");
    assert!(h.query_by_label("Set up the mic").is_none());
}

#[test]
fn a_finished_setup_asks_for_a_restart() {
    let (mut h, _server) = bundled(|pack| {
        assert_eq!(pack, PACK);
        Ok(())
    });
    h.get_by_label("Set up the mic").click();
    until(&mut h, "Restart Windows to finish setting up the mic.");
    assert!(h.query_by_label("Set up the mic").is_none());
}

#[test]
fn a_refused_admin_prompt_says_so_and_keeps_the_button() {
    let (mut h, _server) = bundled(|_| Err(Failure::Refused));
    h.get_by_label("Set up the mic").click();
    until(&mut h, "answered No, so nothing was set up");
    h.get_by_label("Set up the mic");
}

#[test]
fn a_failed_setup_says_why_and_keeps_the_button() {
    let (mut h, _server) = bundled(|_| Err(Failure::Other("exit code 5".into())));
    h.get_by_label("Set up the mic").click();
    until(&mut h, "The setup didn't finish (exit code 5).");
    h.get_by_label("Set up the mic");
}

/// The admin step stand-in for downloads that must not reach it.
fn must_not_run(_: &[u8]) -> Result<(), Failure> {
    Err(Failure::Other("the admin step ran".into()))
}

#[test]
fn no_connection_says_to_connect_and_keeps_the_button() {
    let mut h = download(&closed_url(), &sha256(PACK), must_not_run);
    h.get_by_label("Set up the mic").click();
    until(&mut h, "Could not reach VB-Audio: connect and try again.");
    h.get_by_label("Set up the mic");
    assert!(h.query_by_label_contains("the admin step ran").is_none());
}

#[test]
fn an_http_error_says_to_connect_and_keeps_the_button() {
    let server = Server::new(404, b"not here");
    let mut h = download(&server.url, &sha256(PACK), must_not_run);
    h.get_by_label("Set up the mic").click();
    until(&mut h, "Could not reach VB-Audio: connect and try again.");
    h.get_by_label("Set up the mic");
}

#[test]
fn a_changed_file_runs_nothing_and_says_to_update() {
    let server = Server::new(200, b"another pack");
    let mut h = download(&server.url, &sha256(PACK), must_not_run);
    h.get_by_label("Set up the mic").click();
    until(
        &mut h,
        "The file from VB-Audio changed: update ez-soundboard.",
    );
    h.get_by_label("Set up the mic");
    assert!(h.query_by_label_contains("the admin step ran").is_none());
}

/// The panel for an installed cable that isn't tidied, tidied by `tidier`.
fn untidy(tidier: ez_soundboard::cable_setup::Tidier) -> Harness<'static, App> {
    let status = SharedMicStatus::new(std::sync::Mutex::new(MicStatus {
        live: true,
        cable_untidy: true,
        ..MicStatus::default()
    }));
    let app = App::default()
        .with_mic_status(status)
        .with_cable_tidy(tidier);
    let mut h = Harness::new_ui_state(|ui, app: &mut App| app.ui(ui), app);
    h.run();
    h.get_by_label("Mic setup").click();
    h.run();
    h
}

#[test]
fn an_untidy_cable_offers_the_tidy_and_names_the_new_mic_when_done() {
    let mut h = untidy(|| Ok(()));
    h.get_by_label_contains("names it “ez-soundboard mic” in your call apps");
    h.get_by_label("Finish the mic").click();
    until(&mut h, "Done: in your call app, choose “ez-soundboard mic”");
    assert!(h.query_by_label("Finish the mic").is_none());
}

#[test]
fn a_refused_tidy_says_so_and_keeps_the_button() {
    let mut h = untidy(|| Err(ez_soundboard::cable_setup::Failure::Refused));
    h.get_by_label("Finish the mic").click();
    until(&mut h, "answered No, so nothing changed");
    h.get_by_label("Finish the mic");
}

#[test]
fn a_tidy_cable_shows_no_tidy_button() {
    let h = panel(MicStatus {
        live: true,
        ..MicStatus::default()
    });
    assert!(h.query_by_label("Finish the mic").is_none());
}

#[cfg(windows)]
#[test]
fn on_windows_the_steps_name_the_tidied_cable() {
    let live = MicStatus {
        live: true,
        ..MicStatus::default()
    };
    let h = panel(live);
    h.get_by_label_contains("VB-CABLE is ready.");
    h.get_by_label_contains("Under Input Device, choose “ez-soundboard mic”");
    h.get_by_label(OPTION);
}

#[cfg(windows)]
#[test]
fn on_windows_the_steps_name_cable_output_until_the_tidy() {
    let h = panel(MicStatus {
        live: true,
        cable_untidy: true,
        ..MicStatus::default()
    });
    h.get_by_label_contains("Under Input Device, choose “CABLE Output”");
}

#[cfg(windows)]
#[test]
fn on_windows_a_cable_that_did_not_start_is_named() {
    let h = panel(MicStatus::default());
    h.get_by_label_contains("VB-CABLE is installed but didn't start");
    assert!(h
        .query_by_label_contains("ez-soundboard mic isn't running")
        .is_none());
}
