# Soundux's translations

The `*.json` files in this folder are copied unchanged from soundux-ui, Soundux's interface:

- Source: https://github.com/Soundux/soundux-ui, folder `src/locales/`
- Commit: `34a32a439bdac2bf69323f2afe4d15c2d4a0fb07` (last change to the translations: 2026-11-02)
- Retrieved: 2026-11-18
- Licence: GNU General Public License, version 3 or (at your option) any later version
  (GPL-3.0-or-later, as soundux-ui's `package.json` states). The licence text is in the
  repository's [LICENSE](../../../../LICENSE).
- Authors: the Soundux contributors and the translators on Weblate
  (https://hosted.weblate.org/projects/soundux/).

ez-soundboard reuses a translation only where Soundux's string means the same as its own
(`../strings.toml` names the Soundux key for each one). `cargo run -p ezsb-core --example
import_soundux_locales` turns these files and `../strings.toml` into `../../locales/`, which
the app loads. To take newer translations: copy the newer files over these, update the
commit above, run the example and commit the result.
