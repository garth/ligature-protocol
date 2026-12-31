# Upgrading and uninstalling

## Upgrading

Install the new version on every device around the same time: while the project is alpha,
a release may change what travels between devices, and a device of the previous version may
not understand the new one.

**Linux and macOS**: `lpctl upgrade`. It finds the latest release, verifies its checksum
file against the project's release key (see
[Verifying a download](install.md#verifying-a-download)) and the package against the
checksum, then runs the package's `install.sh`, which replaces the binaries and restarts the
service; your keys and devices stay. A release that does not verify is named and passed over
for the next newest one, if that is still newer than yours. Everything is fetched over HTTPS
from GitHub, and an address anywhere else is refused. `lpctl upgrade --check` only says whether
a newer release exists, and names one only when its checksum file verifies. The same by hand:
[verify the new tarball](install.md#verifying-a-download), unpack it and run
`./install.sh --verified` again (`./install.sh` alone for 0.2.0-alpha and earlier), which is
also the way up from 0.1.1-alpha, whose `lpctl` has no `upgrade`; on a Mac coming from that
version the daemon moves from `~/.local/bin` into `~/Applications/Ligature.app`, macOS asks for
its notifications again, and the old `~/.local/bin/ligatured` is left for you to delete. A
release that changes the store's layout brings it forward on the next start; the change is one
way, so a copy of the data directory (see [Where things live](install.md#where-things-live))
beforehand is the way back.

Once a day, when you run any `lpctl` command on a terminal, it asks the releases page for the
newest version and, when there is one newer than yours whose checksum file verifies, ends with
a line saying so. The check is `lpctl`'s alone: the daemon never contacts anything, the request
carries nothing about you or your devices, and setting `LIGATURE_NO_UPDATE_CHECK=1` switches it
off. The result is kept in `update-check.json` in the data directory.

**macOS permissions after an upgrade**: the app is signed ad hoc, so to macOS every new
version is a new app. Accessibility, Input Monitoring, Screen Recording and, once you have
shared a camera, the Camera and the Microphone are asked for again, and a switch left on in
System Settings for the previous version no longer applies, even though it still shows as
on. Clear the old entries, which also restarts the daemon, then allow each one when macOS
asks:

```sh
lpctl permissions reset
```

It runs `tccutil reset` for Accessibility, its `PostEvent` half, `ListenEvent` (Input
Monitoring), `ScreenCapture`, `Camera` and `Microphone` on `org.ligatureprotocol.ligatured`,
then restarts the agent. macOS asks for Accessibility and Input Monitoring at once, for
Screen Recording at the first share of the screen, and for the Camera and the Microphone at
the first share of a camera. The daemon restarts by itself as each of the first three is
allowed, the other two apply at once, and `lpctl permissions` shows which it holds.

**Android**: install the new APK over the old one. The release APK is signed with the
project's key, so the update keeps the app's identity and data. The version code grows with
every release, including from a pre-release to the release of the same number.

The [changelog](https://github.com/garth/ligature-protocol/blob/main/CHANGELOG.md) says what
each release changed.

## Uninstalling

**Linux and macOS**: `./uninstall.sh` from the unpacked tarball stops and removes the service
and the binaries. Your keys and store stay in the data directory and the logs where they
were; delete them by hand for a fresh identity:

```sh
rm -r ~/.local/share/ligature                           # Linux
rm -r ~/Library/Application\ Support/ligature ~/Library/Logs/ligature   # macOS
```

**Android**: uninstalling the app removes its keys and store with it; nothing is left
behind, and nothing is backed up to a cloud account or transferred to a new phone.

Before you retire a device, [revoke it](devices.md#revoking-a-device) from another: an
uninstalled device cannot announce its own departure, and your other devices would keep
expecting it.
