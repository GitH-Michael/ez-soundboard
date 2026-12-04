# Code signing policy

Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

## What is signed

Only the Windows release builds of ez-soundboard are signed: the
`ez-soundboard-<version>-windows-x86_64-portable.exe` attached to a release in this repository.
They are built from this repository's source code by the release workflow on GitHub, and each
signing is approved by hand. Nothing else is signed: no builds from other sources, no
third-party programs. VB-CABLE, the virtual mic driver by VB-Audio, is not part of the signed
exe; it comes from VB-Audio under VB-Audio's own terms.

## Team roles

- Committers and reviewers: [GitH-Michael](https://github.com/GitH-Michael)
- Approvers: [GitH-Michael](https://github.com/GitH-Michael)

## Privacy policy

This program will not transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it.

The one case: on Windows, when the user clicks **Set up the mic**, ez-soundboard downloads
VB-CABLE (the virtual mic driver by VB-Audio) from VB-Audio's server. That download sends only
what any download sends (the request for the file); ez-soundboard sends no data about the user
or the computer. It uses the network for nothing else.

VB-CABLE is VB-Audio's driver: uninstalling ez-soundboard leaves it installed. To remove it, run
VB-Audio's setup program as administrator and use its **Remove Driver** button.
