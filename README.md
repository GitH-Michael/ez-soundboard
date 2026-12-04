# ez-soundboard

A light soundboard that plays sounds to you and into your mic. It continues
[Soundux](https://github.com/Soundux/Soundux) as a Rust rewrite. See [CREDITS.md](CREDITS.md).

## Windows

Download `ez-soundboard-<version>-windows-x86_64-portable.exe`: one file, no installer. Put it
in any folder and double-click it. Settings are kept in `%APPDATA%`, so moving or replacing the
exe keeps them. LICENSE and CREDITS.md come as separate files beside the download.

The virtual mic on Windows is VB-CABLE. If it isn't installed yet, ez-soundboard shows
**Set up the mic**: click it (it downloads VB-CABLE from VB-Audio), say Yes to Windows' admin and driver
questions, then restart Windows. In your call app, choose "CABLE Output" as the microphone.
VB-CABLE by VB-Audio ([vb-cable.com](https://vb-cable.com)), donationware: free to use,
donations welcome ([vb-audio.com/Cable](https://vb-audio.com/Cable/)). It is a separate
program under VB-Audio's own terms (see CREDITS.md).

Get the exe from this repository's GitHub releases page. Signed releases are signed by
"SignPath Foundation" (see the [code signing policy](CODE_SIGNING_POLICY.md)). Until the first
signed release, the exe is not signed, so Windows may show "Windows protected your PC" the
first time: click **More info**, then **Run anyway**.

Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

## Languages

The window speaks Soundux's 29 languages, with the translations Soundux's translators made on
Weblate. It starts in your system's language (English when that is not one of them); pick
another under **Settings → Language**. Words Soundux has no translation for stay in English.

- Languages whose letters egui's built-in font lacks (Arabic, Persian, Japanese, Tamil, Thai,
  Chinese) use a font installed on your system, found through fontconfig. Without one, the
  Settings screen says so: install a font for that language (for Japanese, say, Noto Sans CJK
  or IPAGothic).
- egui does not shape text yet: right-to-left scripts (Arabic, Persian) are drawn left to
  right, and scripts that join or stack letters (Tamil, Thai) may not look right.
- Messages saved earlier (a stored notice) stay in the language they were made in; the command
  line's `--help` and errors are in English.
