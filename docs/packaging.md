# Packages: .deb and Flatpak

Moved from AGENTS.md "Run and test" (2026-11-27). Commands run from the checkout root.

- .deb (slow: a release build): `wf heavy -- scripts/dev.sh scripts/build-deb.sh` builds
  `/target/debian/ez-soundboard_<version>-1_amd64.deb` with cargo-deb (settings in
  `crates/ez-soundboard/Cargo.toml`, files in `crates/ez-soundboard/packaging/`; a new version needs an entry
  at the top of `packaging/changelog`), runs lintian (fails on errors and warnings) and checks the 15 MB limit.
  Install test in a clean Debian 13 (fast once built, needs network for apt):
  `EZSB_IMAGE=debian:13 scripts/dev.sh bash /src/scripts/deb-install-test.sh` installs it without its
  recommended packages, runs `--version`, then opens the window under Xvfb with a headless PipeWire and checks
  the virtual mic comes up.
- Flatpak (slow: runtimes download once, then a release build; needs network):
  `EZSB_IMAGE=ghcr.io/flathub-infra/flatpak-github-actions:freedesktop-25.08 EZSB_PRIVILEGED=1 wf heavy
  --timeout 5400 -- scripts/dev.sh /src/scripts/build-flatpak.sh` builds from
  `crates/ez-soundboard/packaging/io.github.ez_soundboard.EzSoundboard.yml`, checks `--version` inside the
  Flatpak and leaves `/target/flatpak/ez-soundboard.flatpak`. Runtimes and SDK live once in
  `EZSB_CACHE_DIR/flatpak` (`/flatpak`), shared by all checkouts; it refuses (exit 3) to download missing ones under `EZSB_MIN_FREE_GB`, and uninstalls unused ones after a build. Flathub's image, not the dev one: Debian 13's
  Flatpak is too old for the 25.08 runtime. `EZSB_PRIVILEGED=1` runs the (rootless) container privileged for
  flatpak-builder's sandbox.
