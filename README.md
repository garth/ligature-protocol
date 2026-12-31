# Ligature Protocol (LP)

> **Status: alpha.** Release packages for Linux, macOS and Android are on the
> [Releases page](https://github.com/garth/ligature-protocol/releases), tagged
> `vX.Y.Z-alpha`: the reference implementation shares the clipboard, notifications and
> files, one keyboard and mouse, and screens watched and driven from another device,
> between a Linux machine, a Mac and an Android phone (milestones 1 to 5, 7 and 8).
> 0.3.0-alpha adds casting, sound and cameras (milestones 9 and 10), which have run only in
> part between the Linux machine and the phone and not yet on the Mac. Nothing is
> stable yet: the specification is a draft and the wire format may change between releases.

Ligature Protocol binds the devices a person owns, and the devices a household shares,
into one trusted group, whatever they run: Linux and macOS desktops and laptops, Android
phones and tablets, home hubs. Any device can discover and use the capabilities of the
others: paste on the laptop what was copied on the phone, see the phone's notifications on
the desktop, send a file to the tablet, put a photo on the living-room TV. It is an open
protocol with no vendor, account or server behind it, built on existing open standards, so
that devices from different makers work together the way one maker's devices do. It exists
in part as an open alternative to closed ecosystems such as Apple's, in which a person no
longer fully owns the devices they paid for: what they may run, read or connect is decided
for them. Where LP leaves out a capability of such a system, it is only because the system
is closed and does not give people the freedom to use their own hardware as they choose,
and the documentation says so each time.

## Principles

- **Local-first.** Devices talk to each other directly. Everything works on a LAN with no
  internet connection.
- **No server, no database, nothing to recover.** Devices keep a small local store of
  signed facts and gossip them to each other. Lose every device and you rebuild by
  re-pairing; nothing else is lost.
- **Capabilities are live.** A device announces what it can do when it connects and the
  offer disappears when it leaves. Nothing about capabilities is ever stored.
- **No account.** You are a signing key, created on your first device. Pairing is a
  proximity ceremony: scan a code, compare a short code, done. One ceremony makes a device
  known to all your devices.
- **End-to-end encrypted, with least exposure.** Every pair of devices talks over its own
  QUIC/TLS 1.3 session authenticated by device keys. No hub, relay or other device of yours
  can decrypt data it does not need.
- **Build on open standards.** QUIC with raw-public-key TLS for transport and encryption,
  mDNS/DNS-SD and BLE for discovery, Matrix-style cross-signing for device trust, JSON
  Schema for records and messages.
- **Helpers are replaceable and untrusted.** Remote connectivity may use discovery,
  hole-punching and relay services. Any helper may be operated by anyone, is listed in the
  user's own records, and is never trusted with plaintext or identity.
- **Permission across people, not just devices.** Shared devices with several accounts
  and groups such as a household are first-class. Your own devices work together without
  prompts; using someone else's device or capability asks the person who is there. A
  device the household owns, like a lamp or the living-room TV, is registered to the
  group, paired once and works for every member. With nobody signed in it can reach
  nothing of anyone's: your data gets to the TV because you send it there. Sending a
  photo to a family member's phone asks them, then it arrives.
- **Interoperate, don't replace.** Bridge to KDE Connect, LocalSend, Matter/Thread,
  CalDAV/CardDAV and Syncthing where practical.

## Architecture

```mermaid
flowchart TB
    subgraph Identity["Identity layer"]
        KEY["Master signing key, self-signing and<br/>user-signing keys, self-chosen name"]
    end

    subgraph Trust["Device trust layer"]
        XS["Proximity ceremony signs a key with a role:<br/>binding (mine) · principal (device I use) · person (known)"]
    end

    subgraph Crypto["Encryption layer"]
        SESSION["Pairwise QUIC/TLS 1.3 session,<br/>raw public keys, least exposure"]
    end

    subgraph Transport["Transport layer: QUIC (RFC 9000)"]
        QUIC["One QUIC connection per device pair,<br/>one stream per capability,<br/>device keys as TLS raw public keys"]
        LAN["Local discovery:<br/>mDNS/DNS-SD + BLE"]
    end

    subgraph Helpers["Optional, untrusted helpers (remote only)"]
        DISC["Discovery:<br/>signed records in a DHT (pkarr)<br/>or in the user's own records"]
        PUNCH["Hole-punch coordination"]
        RELAY["Relay<br/>(default: the user's home hub)"]
    end

    subgraph Caps["Capability layer"]
        ADV["Advertise typed capabilities"]
        GRANT["Discover, request, grant"]
        USE["Notifications, clipboard, files, sharing,<br/>remote input, media, telephony,<br/>displays, sensors"]
    end

    subgraph State["Local state, per device"]
        STORE["Local store: own keys, trusted devices,<br/>revocations, issued grants, group membership"]
        GOSSIP["Gossip of signed facts<br/>at the start of every session"]
    end

    KEY --> XS --> SESSION --> QUIC --> ADV --> GRANT --> USE
    LAN -. "finds peers" .-> QUIC
    DISC -. "addresses only" .-> QUIC
    PUNCH -. "addresses only" .-> QUIC
    RELAY -. "ciphertext only" .-> QUIC
    XS -. "verified against" .-> STORE
    STORE <-. "exchanged over" .-> GOSSIP
    GOSSIP -. "rides on" .-> QUIC
```

Nothing routes through a server. A device proves it belongs to you by presenting its key
signed by your self-signing key; revocations and other signed facts travel between your
devices when they meet. Data flows directly between devices over QUIC, or through a relay
that sees only ciphertext when a direct path is impossible. The QUIC/TLS session between
two devices is the end-to-end encryption; there is no group key, so nothing can be read by
a device that was not meant to read it. An optional integration generates
Headscale/WireGuard configurations for users who want a full home-network overlay.

## Repository layout

| Path | Contents |
| --- | --- |
| `docs/spec/` | The protocol specification (draft) |
| `docs/adr/` | Architecture decision records |
| `docs/milestones/` | One plan per milestone, with the non-protocol decisions made while implementing it |
| `docs/security-audit/` | Dated security audits, the latest linked below and from `SECURITY.md` |
| `docs/glossary.md`, `docs/prior-art.md` | Terminology and related work |
| `schemas/` | Draft JSON Schemas for LP's records and messages (`org.ligatureprotocol.*` type names) |
| `impl/` | Rust reference implementation (cargo workspace) |
| `vectors/` | Conformance vectors any implementation can run |

## Reference implementation

The `impl/` workspace contains:

- `lp-core`: shared types and the capability model
- `lp-identity`: master key, pairing ceremony, cross-signing roles, local trust store
- `lp-crypto`: signing and session key material for raw-public-key TLS
- `lp-transport`: QUIC connections, local discovery (mDNS); the remote discovery and relay
  clients are placeholders
- `ligatured`: the user daemon (control socket; systemd user unit and launchd agent)
- `lpctl`: the command line: pairing, files, the input layout, screens, permissions, upgrade
  and diagnostics
- `lpview`: the screen viewer, a window showing another device's display and driving it, or
  showing one of its cameras
- `lp-vectors`: conformance vector formats and loader (test support; the vectors live in
  `vectors/`)
- `ligature-android`: the daemon as a library for the Android app in `impl/android`, with
  Kotlin bindings generated by UniFFI
- `lp-macos`: the macOS pasteboard, notification centre, input taps and screen capture behind
  a safe API, for `ligatured` on a Mac
- `integrations/wireguard-integration`: non-core; generates Headscale/WireGuard peer
  configs from the device list

`packaging/` holds the install and uninstall scripts and the tarball packaging the release
workflow uses, `scripts/` the release script, and `CHANGELOG.md` the release notes.

What works today: a Linux machine, a Mac and an Android phone (LineageOS) on the same LAN
pair with the proximity ceremony, started from `lpctl pair` on the desktops and from the
app on the phone, which shows its offer as a QR code; text copied on any of them can be
pasted on the others, with no server, account or internet connection. The clipboard
carries rich text, images and files too: small content is pushed as it is copied, and large
content is announced and fetched only when an application pastes it. The phone receives
by itself and sends with a tap (a quick-settings tile, the notification, the share sheet),
because Android lets only a focused app read the clipboard. A notification posted on the
phone or the Linux machine appears on the other devices, with the app's name and icon and
the device it came from, and dismissing it anywhere clears it elsewhere where the platform
allows; the Mac displays but cannot read its own. Revoking a device stops it connecting,
and pairings survive a restart. A file shared from the phone, or sent with `lpctl files
send` from a desktop, lands in the other device's download folder, several at once where the
receiver allows, with progress and a cancel at either end, and a device can fetch a file
another has offered. The Linux machine and the Mac share one keyboard and mouse: the
pointer crosses from one to the other at a mapped edge, with keys typing what they mean on
the controlling keyboard, and the phone drives either desktop as a touchpad with a keyboard
field ([user guide](docs/guide/input.md)); with Ligature on under Accessibility the phone is
driven from the desktops too, and sends what you copy by itself. Any of the three devices
can watch another's screen, in `lpview` on the desktops or in the app on the phone, after the
sharing device's own consent, and drive it from the picture
([user guide](docs/guide/screen.md)). This is the scope of
[milestone 1](docs/milestones/01-clipboard-poc.md),
[milestone 2](docs/milestones/02-android-clipboard.md),
[milestone 3](docs/milestones/03-notifications.md),
[milestone 4](docs/milestones/04-files.md),
[milestone 5](docs/milestones/05-rich-clipboard.md),
[milestone 7](docs/milestones/07-shared-input.md) and
[milestone 8](docs/milestones/08-remote-desktop.md). New in 0.3.0-alpha: a
screen or one window cast from the device that has it to another, and the sharing
device's sound with every share ([milestone 9](docs/milestones/09-cast-and-sound.md)),
implemented on all three platforms and so far run only as a Linux display cast to the phone;
and a camera watched from another device, with its microphone, or used by a Linux machine's
programs as a webcam ([milestone 10](docs/milestones/10-camera.md)), run between the Linux
machine and the phone and written but not yet run on the Mac. Everything else in the
specification is unimplemented.
Apple phones and tablets are off the roadmap for now, because iOS does not let a person run
an always-on peer on a device they own; what the platform would allow is recorded in the
[platform notes](docs/spec/08-platform-notes.md#4-ios-and-ipados).

### Install

Each [release](https://github.com/garth/ligature-protocol/releases) carries a tarball for
Linux (x86_64 and aarch64) and macOS (universal) and an APK for Android. On a
desktop, verify the tarball ([how](docs/guide/install.md#verifying-a-download)), unpack it and run
`./install.sh --verified` (`./install.sh` alone up to 0.2.0-alpha, which does not know the
option): it puts `lpctl` and `lpview` in `~/.local/bin`
and the daemon there too on Linux or in `~/Applications/Ligature.app` on macOS, and runs
the daemon as a user service that starts at login, a systemd user unit on Linux and a
launchd agent on macOS (`./uninstall.sh` reverses it, leaving your
identity in place). Then `lpctl init --name "Your Name"` on your first device, or
`lpctl pair` with the offer shown by a device that already has your keys; `lpctl status`
shows the daemon. The service fixes the UDP port at 47471, so one firewall rule lets your
other devices dial in. On the phone, install the APK and open it (the
[app's README](impl/android/README.md) has the first run).
Every release also carries `SHA256SUMS` signed with the project's release key; the
[install guide](docs/guide/install.md#verifying-a-download) has the key and the commands
that verify a download. On a desktop that is already installed, `lpctl upgrade` fetches the
latest release, verifies it the same way and installs it, and `lpctl` mentions a newer
release once a day.

From a checkout, the same install with the binaries you build:

```sh
cd impl
cargo build --release -p ligatured -p lpctl -p lpview
../packaging/install.sh target/release
```

On Linux the build needs xkbcommon's development files: `libxkbcommon-dev` on Debian and
Ubuntu, `libxkbcommon-devel` on Fedora, `libxkbcommon` on Arch.

State lives in the platform's data directory, `~/.local/share/ligature` on Linux
(`$XDG_DATA_HOME`) and `~/Library/Application Support/ligature` on macOS, and the control
socket in `$XDG_RUNTIME_DIR/ligature` or `$TMPDIR/ligature`; `--data-dir`, `--runtime-dir`
or `LIGATURE_DATA_DIR` and `LIGATURE_RUNTIME_DIR` move them, for a daemon run by hand
(`cargo run -p ligatured -- --data-dir data`) or two on one machine. `--port` or
`LIGATURE_PORT` fixes the UDP port, which is otherwise one the system assigns. A daemon that
ran by hand with `--data-dir data` keeps its identity when that directory is moved to the
platform location before the service starts.

### Releases

The version under `[workspace.package]` in `impl/Cargo.toml` is the project's: every crate
and the Android app take theirs from it, and `CHANGELOG.md` records what each release
carries. `scripts/release.sh X.Y.Z` bumps it to `X.Y.Z-alpha` (every release carries
the `-alpha` suffix while the project is alpha), dates the changelog section and commits;
that commit goes to `main` through a pull request. The packages are then made once, tried, and
published as they are (ADR 0048):

1. Start the Release workflow by hand on `main` (Actions, Release, Run workflow) and approve it
   when it asks. This dry run builds the packages for every platform and signs them, and leaves
   the six files of a release on its run.
2. Fetch them from a checkout of the same commit, and try them on the devices. The script
   verifies them and prints the command that tags them, which you keep for the next step:

   ```sh
   git fetch origin && git switch --detach origin/main
   scripts/fetch-signed.sh ../ligature-vX.Y.Z-alpha
   ```

3. Run that command, in which the tag's message carries the SHA-256 of the `SHA256SUMS` you
   tried, check the tag and push it. The workflow publishes the files the dry run signed as a
   GitHub release, marked a pre-release, with the changelog section as its notes:

   ```sh
   git tag -a vX.Y.Z-alpha COMMIT -m "Ligature Protocol vX.Y.Z-alpha" -m "SHA256SUMS: DIGEST"
   scripts/check-tag.sh X.Y.Z-alpha ../ligature-vX.Y.Z-alpha .
   git push origin vX.Y.Z-alpha
   ```

A dry run is refused on any branch but `main`, and for a version that already has a tag. A tag
publishes nothing when its commit is not on `main`, or has no signed files or more than one set
of them, or when the checksum in its message is missing or is not that of the files; after a
second dry run of one commit, delete the artifact that was not tried. When a trial fails, delete
that run's signed artifact too, since the fix is a new commit with files of its own. GitHub keeps
the files for 90 days.

Signing runs in the GitHub environment `release`, whose reviewer approves each dry run and which
holds the keys as secrets (ADR 0048): `MINISIGN_SECRET_KEY` for the checksum file, and
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and
`ANDROID_KEY_PASSWORD` for the APK. The run fails and names the secret when one is missing, and
fails when the APK's certificate is not the one every release has had.
Create the environment with its reviewer before the workflow first runs, since GitHub makes a
missing one without any.

## Roadmap

Each milestone has a plan under `docs/milestones/` with its scope, non-goals, decisions, exit
criteria and task breakdown, written before the work starts. One person's devices on one
LAN remain the setting until these are done; groups, relays and sharing between people
follow them.

1. **Clipboard between a Linux machine and a Mac.** Done
   ([plan](docs/milestones/01-clipboard-poc.md)).
2. **An Android phone joins them.** Done ([plan](docs/milestones/02-android-clipboard.md)).
3. **Notifications among all of a person's devices.** Done: a notification posted on any
   device that can see its own appears on every device that displays them, dismissed
   everywhere at once ([plan](docs/milestones/03-notifications.md)).
4. **File transfer among a person's devices.** Done: a file chosen on any device lands on
   another over the LP session itself, several at once where the receiver allows, with
   progress and cancel, and a receiver can fetch content a sender has offered
   ([plan](docs/milestones/04-files.md)).
5. **A clipboard that carries rich text, images and files.** Done: a `set` carries several
   representations of one selection, small content is pushed on copy, and
   large content is announced and fetched only when pasted
   ([plan](docs/milestones/05-rich-clipboard.md)).
6. **The phone's SMS and calls, and media control.** Planned: messages and calls that
   reach the phone shown and answered on the desktops, a message or a call placed through
   the phone from a desktop, and any device's player driven from the others
   ([plan](docs/milestones/06-phone-and-media.md)).
7. **One keyboard and mouse across the desktops, the phone as a touchpad.** Done and
   released in 0.2.0-alpha: the first device-scoped capability
   ([plan](docs/milestones/07-shared-input.md)).
8. **A screen viewed, then controlled, from another device.** Done and released in
   0.2.0-alpha ([plan](docs/milestones/08-remote-desktop.md)).
9. **A screen or a window cast to another device, with its sound.** In 0.3.0-alpha:
   a share started from the device that has the picture, windows beside displays, and Opus
   sound on the share's stream. A Linux display has been cast to the phone; the rest of its
   run with the real devices is pending
   ([plan](docs/milestones/09-cast-and-sound.md)).
10. **A camera used from another device, as a picture and as a webcam.** In
    0.3.0-alpha: a camera shared with its microphone from all three platforms and shown on all
    three, and presented to a Linux machine's programs as a webcam. A Mac and the phone do
    not present one, since neither system lets an app offer a camera to other programs. Run
    between the Linux machine and the phone; its run on the Mac is pending
    ([plan](docs/milestones/10-camera.md)).

Not planned: Apple phones and tablets, for the reasons in the
[platform notes](docs/spec/08-platform-notes.md#4-ios-and-ipados): the platform is closed,
and the limit is Apple's choice about the owner's device, not the protocol's.

## Documentation

Everything below is also published, with the user guide and the specification side by
side, at [ligatureprotocol.org](https://ligatureprotocol.org/).

- [User guide](docs/guide/index.md): [install](docs/guide/install.md),
  [first steps](docs/guide/first-steps.md), [the clipboard](docs/guide/clipboard.md),
  [notifications](docs/guide/notifications.md), [files](docs/guide/files.md),
  [keyboard and mouse](docs/guide/input.md), [screens](docs/guide/screen.md),
  [cameras](docs/guide/cameras.md), [your devices](docs/guide/devices.md),
  [upgrading and uninstalling](docs/guide/upgrade-uninstall.md) and
  [troubleshooting](docs/guide/troubleshooting.md)
- [Specification overview](docs/spec/00-overview.md)
- [Shared devices and groups](docs/spec/10-shared-devices-and-groups.md)
- [Milestone 1 plan: a Linux machine and a Mac share the clipboard](docs/milestones/01-clipboard-poc.md)
- [Milestone 2 plan: an Android phone joins them](docs/milestones/02-android-clipboard.md)
  and [the Android app](impl/android/README.md)
- [Milestone 3 plan: notifications between all the devices](docs/milestones/03-notifications.md)
- [Milestone 4 plan: file transfer among a person's devices](docs/milestones/04-files.md)
- [Milestone 5 plan: the clipboard carries rich text, images and files](docs/milestones/05-rich-clipboard.md)
- [Milestone 6 plan: the phone's SMS and calls, and media control](docs/milestones/06-phone-and-media.md)
- [Milestone 7 plan: one keyboard and mouse across the desktops](docs/milestones/07-shared-input.md)
- [Milestone 8 plan: a screen viewed, then controlled, from another device](docs/milestones/08-remote-desktop.md)
- [Milestone 9 plan: a screen or a window cast to another device, with its sound](docs/milestones/09-cast-and-sound.md)
- [Milestone 10 plan: a camera used from another device, as a picture and as a webcam](docs/milestones/10-camera.md)
- [Architecture decisions](docs/adr/)
- [Glossary](docs/glossary.md)
- [Prior art](docs/prior-art.md)
- [Contributing](CONTRIBUTING.md)
- [Security policy](SECURITY.md) and the
  [security audits](docs/security-audit/), the latest from
  [2026-11-08](docs/security-audit/ligature-security-audit-2026-11-08.md)

## Sponsors

Organisations that support the project's development. Tiers are Gold, Silver and Bronze;
a tier appears here as soon as it has a sponsor. To sponsor Ligature, get in touch through
the [discussions](https://github.com/garth/ligature-protocol/discussions).

### Gold

<a href="https://nordstack.co.uk"><picture>
<source media="(prefers-color-scheme: dark)" srcset="docs/assets/sponsors/nordstack-dark.svg">
<img alt="NordStack" src="docs/assets/sponsors/nordstack.svg" width="300">
</picture></a>

[NordStack Ltd](https://nordstack.co.uk), an independent UK software firm.

## Licence

Code is licensed under [Apache-2.0](LICENSE). The specification text under `docs/` is
licensed under [CC-BY-4.0](LICENSE-SPEC).
