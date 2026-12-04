# Main journeys
End-to-end tests, one per path a user takes (kit rule 2026-11-25). All run in the slow Checks command above;
"real" = the ez-soundboard binary under Xvfb, "harness" = egui_kittest clicking the real widgets in the test
process. `journeys.rs` drives the real window as a person does: it finds each button by its label (on the
accessibility bus, as a screen reader would), clicks it with the mouse, types with the keyboard, and records
the sound on "ez-soundboard mic". Full table: `.workflow/notes/main-journeys-explore.md`.
- First start: `journeys.rs` first_start… (real: welcome screen, folder dialog, board); default-mic setup:
  `default_mic.rs` (real), `first_run.rs` (harness).
- Add a folder tab, click a sound, hear it on "ez-soundboard mic": `journeys.rs` a_click… (real, mouse);
  `tabs.rs`, `board.rs` (harness), `virtual_mic.rs` (real, played by command).
- Hotkey plays and stops (X11): `hotkeys_instance.rs` (real, xdotool).
- Hotkey on Wayland: `hotkeys_desktop.rs` (harness, fake portal); real desktop: owner check.
- Search and favourites: `journeys.rs` a_sound_typed… (real: type, click a result, hear it); `search.rs`
  (harness, favourites too).
- Import from Soundux: `journeys.rs` a_sound_imported… (real: import in Settings, click, hear it); `import.rs`
  (harness).
- Close to tray, reopen, quit: `tray.rs` (real, stand-in tray).
- Start to the tray (the sign-in start, `--tray`), a second start, Close to tray off: `tray.rs` (real, stand-in tray).
- Settings (volume, device, theme, view): `audio_controls.rs`, `saved_settings.rs`, `views_volume.rs` (harness).
- Language: `languages.rs` (harness).
- Windows mic setup (click "Set up the mic", download VB-CABLE with progress, check, admin step, restart
  notice): `mic_setup.rs` a_click_downloads… (harness clicking the real button, local server in the test,
  admin step stubbed; also under Wine with `windows.sh test`); failures (offline, HTTP error, changed file)
  in the same file, `download.rs` (local server).
- Command interface: `instance.rs`, `cli.rs` (real); Windows pipe: `pipe.rs` under Wine (`windows.sh test`).
