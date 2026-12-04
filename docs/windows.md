# Windows build and checks

All run from the checkout root, in the dev container (see AGENTS.md "Run and test").

- Windows build (slow; cross-compiled with MinGW, needs an image built after 2026-11-20):
  `wf heavy -- scripts/dev.sh scripts/windows.sh build` makes
  `/target/x86_64-pc-windows-gnu/release/ez-soundboard-<version>-windows-x86_64-portable.exe`, the
  download (one file, no installer; LICENSE and CREDITS.md go beside it as separate release files;
  settings in `%APPDATA%`), and the zip `ez-soundboard-<version>-windows-x86_64.zip` (the exe with
  LICENSE, CREDITS.md, README.md); prints both sizes and the DLLs the exe needs, and fails past 15 MB.
  The build makes no network request: the exe does not carry VB-CABLE. "Set up the mic" downloads
  its driver pack (`VBCABLE_Driver_Pack46.zip`) from VB-Audio at the click and checks it against
  the SHA256 pinned in `src/download.rs` (#75); a new pack from VB-Audio means a new URL and hash
  there.
  Unsigned: Windows may show "Windows protected your PC" → "More info" → "Run anyway" (README says so).
  `scripts/dev.sh scripts/windows.sh portable-check` (after the build) copies the portable exe alone into
  an empty folder and starts it under Wine on Xvfb, in a fresh Wine prefix: exit 0 only if `--version`
  prints the version, the window appears, and the exe installed itself (the exe in
  `%LOCALAPPDATA%\Programs\ez-soundboard`, the Start Menu shortcut, the Apps list entry, and the window
  is the installed copy's); a line names each missing part. `scripts/dev.sh env EZSB_SKIP_INSTALL=1
  scripts/windows.sh portable-check` starts it with the install skipped, to see the check fail. With `EZSB_SHOT=/shots/<name>.png` it also saves a screenshot of the window.
  `scripts/dev.sh scripts/windows.sh check` runs fmt and clippy for the Windows target.
- Windows tests under Wine (slow, ~10 min with a build): `wf heavy -- scripts/dev.sh scripts/windows.sh
  test` runs `cargo test --target x86_64-pc-windows-gnu` under Wine on Xvfb (cargo test arguments
  after `test`). The Wine prefix lives in `/target/wine`, set up on the first run. Linux-only tests
  (PipeWire, the socket file, Unix signals, the D-Bus tray) are gated off there.
