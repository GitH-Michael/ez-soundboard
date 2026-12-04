# Credits

ez-soundboard continues [Soundux](https://github.com/Soundux/Soundux), the cross-platform
soundboard, as a Rust rewrite. Thanks to the people who made it:

- [Soundux](https://github.com/Soundux/Soundux): the soundboard ez-soundboard continues (GPL-3.0).
- [Curve](https://github.com/Curve): Soundux author.
- [D3SOX](https://github.com/D3SOX): Soundux author.
- [The Weblate translators](https://hosted.weblate.org/projects/soundux/): Soundux's translations.
- [pipewire-rs](https://gitlab.freedesktop.org/pipewire/pipewire-rs) (MIT): its examples showed how to set up the virtual mic stream.

## VB-CABLE (Windows)

On Windows, ez-soundboard sets up VB-CABLE by VB-Audio ([vb-cable.com](https://vb-cable.com)),
donationware: free to use, donations welcome. Get it or donate at
<https://vb-audio.com/Cable/>. VB-CABLE is a separate proprietary program, not under
ez-soundboard's GPL: when you click "Set up the mic", the app downloads its driver pack
(VBCABLE_Driver_Pack46.zip) from VB-Audio's own site, checks it against a pinned SHA256, and
runs VB-Audio's installer unchanged. This download is the app's only network use; the exe
itself does not carry VB-CABLE.

ez-soundboard is not affiliated with Soundux or its authors. It uses a new name and a new
icon, and no Soundux branding.

## Translations

The window's translations come from Soundux's interface,
[soundux-ui](https://github.com/Soundux/soundux-ui), made by the Soundux contributors and the
[translators on Weblate](https://hosted.weblate.org/projects/soundux/). Its locale files are
GPL-3.0-or-later and kept unchanged in `crates/ezsb-core/i18n/soundux/`, with their source,
commit and licence in that folder's `NOTICE.md`. The converted files the app loads, in
`crates/ezsb-core/locales/`, point to it from `crates/ezsb-core/locales/NOTICE.md`.

Files borrowed from other projects keep their licence notice next to them.

ez-soundboard is licensed under the GNU General Public License, version 3 or (at your option)
any later version (GPL-3.0-or-later). See [LICENSE](LICENSE).
