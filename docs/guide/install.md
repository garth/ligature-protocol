# Install

Every [release](https://github.com/garth/ligature-protocol/releases) carries one package
per platform:

| File | For |
| --- | --- |
| `ligature-<version>-linux-x86_64.tar.gz` | Linux on an Intel or AMD machine |
| `ligature-<version>-linux-aarch64.tar.gz` | Linux on an ARM machine |
| `ligature-<version>-macos-universal.tar.gz` | Any Mac, Intel or Apple silicon |
| `ligature-<version>-android.apk` | Android 10 or later |

Install the same version on every device: the protocol is still changing between releases.

## Verifying a download

Check a release before you unpack or install it. Beside its four packages it carries
`SHA256SUMS`, their checksums, and `SHA256SUMS.minisig`, that file's signature by the
project's release key, made with [minisign](https://jedisct1.github.io/minisign/). The public
key is:

```text
RWRG8kOII0tLS+Ll66WZ15knTjMWMnxqIxyRfwJRiMB64wBRsGxJy2BJ
```

1. Install `minisign` from your package manager (`brew install minisign` on a Mac).
2. Download the package for your platform, `SHA256SUMS` and `SHA256SUMS.minisig` into the same
    new directory, and keep their names.
3. In that directory, on Linux:

    ```sh
    minisign -Vm SHA256SUMS -P RWRG8kOII0tLS+Ll66WZ15knTjMWMnxqIxyRfwJRiMB64wBRsGxJy2BJ &&
      sha256sum --ignore-missing -c SHA256SUMS
    ```

    On a Mac:

    ```sh
    minisign -Vm SHA256SUMS -P RWRG8kOII0tLS+Ll66WZ15knTjMWMnxqIxyRfwJRiMB64wBRsGxJy2BJ &&
      shasum -a 256 --ignore-missing -c SHA256SUMS
    ```

The first command prints the trusted comment, `ligature-protocol v<version>`, which has to name
the version you downloaded. The second prints the package's name and `OK`. If either says
anything else, do not unpack or install the package: it is not the project's, or it is damaged.

`lpctl upgrade` makes the same checks by itself. For the phone, run them on a computer and send
the APK to the phone from there. Android checks an update by itself, since it installs one only
when it is signed with the same key as the app it replaces.

## Linux

The daemon runs as a systemd user service and expects a Wayland session for the clipboard
(Hyprland is the first target; any compositor with the `wlr-data-control` protocol should
work) and a notification daemon on the session bus for notifications.

1. [Verify the download](#verifying-a-download), then unpack the tarball:

    ```sh
    tar xzf ligature-<version>-linux-x86_64.tar.gz
    cd ligature-<version>-linux-x86_64
    ```

    and run its installer. From 0.3.0-alpha on:

    ```sh
    ./install.sh --verified
    ```

    Up to 0.2.0-alpha, whose installer stops at that option:

    ```sh
    ./install.sh
    ```

    `--verified` says that you have checked the tarball. The installer cannot check that for
    you, since it comes out of the same tarball: without the option it stops and reminds you.

    The installer copies `ligatured`, `lpctl` and `lpview` to `~/.local/bin`, installs the `ligatured`
    user unit and starts it. Make sure `~/.local/bin` is on your `PATH`.

2. Open the port. The service fixes the daemon's UDP port at 47471 so that one firewall rule
    lets your other devices dial in. With ufw:

    ```sh
    sudo ufw allow 47471/udp
    ```

    Without the rule the machine can still dial your other devices, but they cannot dial it,
    so it connects only when it finds them first.

3. Check it:

    ```sh
    lpctl status
    journalctl --user -u ligatured -f
    ```

The daemon does not need a graphical session to run: it finds the compositor's socket on its
own, advertises the clipboard only while a compositor is reachable, and keeps gossiping and
receiving files when none is.

Sharing the screen and watching another device's with `lpview` use programs the installer
does not bring, since the daemon links no video library: ffmpeg with an H.264 encoder
(`libx264`; VA-API is used instead where a test encode on the GPU works) to share and to
watch, and GStreamer's command-line tools with its PipeWire plugin (`gstreamer` and
`gst-plugin-pipewire` on Arch, `gstreamer1.0-tools` and `gstreamer1.0-pipewire` on Debian and
Ubuntu) to share through the ScreenCast portal. Without the plugin a compositor with
`wlr-screencopy`, Hyprland among them, is captured directly instead; without ffmpeg the
machine offers neither, which `lpctl screen status` shows.

Sharing a camera, and presenting another device's as a webcam, use the same two and
PipeWire's own tools, which come with PipeWire (`pw-dump`, `pw-record` and `pw-loopback`),
and `pactl` ([Cameras](cameras.md#what-each-platform-needs)).

Sharing the keyboard and mouse needs, to be driven, a compositor with the virtual pointer and
virtual keyboard protocols (Hyprland and Sway have them; GNOME and KDE Plasma give
applications no virtual pointer, so they cannot be driven), and to drive others a desktop
portal with InputCapture (`xdg-desktop-portal-hyprland` 1.4.1 or later). The portals for
input and for screens are reached only once the session has passed `WAYLAND_DISPLAY` and
`XDG_CURRENT_DESKTOP` to the systemd user manager, which uwsm does; on a session that does
not, run `dbus-update-activation-environment --systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP`
when the compositor starts, since the daemon waits for them before it offers input or
screens.

## macOS

The daemon runs as a per-user launchd agent that starts at login.

1. [Verify the download](#verifying-a-download), then unpack the tarball:

    ```sh
    tar xzf ligature-<version>-macos-universal.tar.gz
    cd ligature-<version>-macos-universal
    ```

    and run its installer. From 0.3.0-alpha on:

    ```sh
    ./install.sh --verified
    ```

    Up to 0.2.0-alpha, whose installer stops at that option:

    ```sh
    ./install.sh
    ```

    `--verified` says that you have checked the tarball. The installer cannot check that for
    you, since it comes out of the same tarball: without the option it stops and reminds you.

    The installer copies `lpctl` and `lpview` to `~/.local/bin` and the daemon, inside
    `Ligature.app`, to `~/Applications`, writes
    `~/Library/LaunchAgents/org.ligatureprotocol.ligatured.plist` and loads it. The port is
    fixed at 47471 here too; if the macOS firewall is on, allow Ligature when it asks.

2. The binaries and the bundle are signed ad hoc, not notarised. If macOS refuses to run
    them after a browser download, clear the quarantine flag on the unpacked directory and
    run the installer again:

    ```sh
    xattr -dr com.apple.quarantine .
    ```

3. To share the Mac's screen, and to watch another device's with `lpview`, install ffmpeg
    (`brew install ffmpeg`). The first time another device asks to see the Mac's screen,
    macOS asks whether Ligature may record the screen, and that first share is refused.
    Allow Ligature under System Settings, Privacy & Security, Screen Recording
    (`lpctl permissions open screen-recording` opens that page). macOS applies the
    permission only to a new start, so the daemon restarts by itself within a few seconds of
    seeing it allowed, and the next share works.

    While the screen is shared the menu bar shows macOS's own sharing indicator, and
    stopping the share there ends it.

    Sharing the Mac's camera needs ffmpeg too. The first time another device watches it,
    macOS asks whether Ligature may use the camera, and then the microphone; the share
    waits for your answer, and no restart follows ([Cameras](cameras.md)).

4. Allow notifications once. When the daemon first starts, macOS asks whether Ligature may
    send notifications; click **Allow**, and your other devices' notifications show from
    then on.

5. Allow input sharing if you want it. When the daemon first starts, macOS also asks about
    Input Monitoring and Accessibility for Ligature; both are under System Settings, Privacy
    & Security, where some macOS versions list Ligature's Accessibility switch under Device
    Control and Data Access instead. With Accessibility allowed your other devices can drive
    the Mac's pointer and keyboard; with Input Monitoring as well, the Mac's own keyboard and
    mouse can drive theirs. Until then the Mac leaves input alone and offers none. As with
    Screen Recording, the daemon restarts by itself once you allow either, so they take
    effect without your restarting anything.

    `lpctl permissions` lists the permissions with which the daemon holds, the camera's and
    the microphone's among them, and `lpctl permissions open accessibility` (or
    `input-monitoring`, `screen-recording`, `camera`, `microphone`) opens the page where
    each is turned on, asking macOS first so that Ligature is listed there. macOS lets
    nothing but you turn one on. Changing Input Monitoring later turns Accessibility off as
    well, so turn it back on afterwards. macOS ties them all to the app's ad hoc signature,
    so after an upgrade, or a build of your own, allow them again
    ([Upgrading](upgrade-uninstall.md#upgrading)).

6. Check it:

    ```sh
    lpctl status
    tail -f ~/Library/Logs/ligature/ligatured.log
    ```

## Android

1. [Verify the APK](#verifying-a-download) on a computer and send it to the phone. Allow
    installs from the source you use (your browser or file manager) and open the APK.
    The release APK is signed with the project's key; an update installs over the previous
    version and keeps your identity.
2. Open Ligature once. It starts the node as a service and asks to post notifications on
    Android 13 and later: allow it, since transfers, received files and the clipboard's
    **Save** all arrive as notifications. From then on the node starts by itself when the
    phone boots and after an update, and the app need not be open. Android requires a
    notification while a service like this runs, so "Ligature is running" sits in the silent
    group; swipe it away if you like, and the node keeps running. It comes back the next
    time the node starts.
3. Tap **Battery settings** when the screen offers it and allow unrestricted battery use.
    Without it Android stops the node when the phone has been idle for a while.
4. For the phone's notifications to reach your other devices, tap **Notification access** and
    enable Ligature; see [Notifications](notifications.md).
5. To control the phone from your other devices, have what you copy on it sent by itself,
    and have a request to watch it open Android's dialog at once, tap **Accessibility
    settings** under **Remote control** and turn Ligature on; if Android calls the setting
    restricted, open Ligature's page in Settings, choose **Allow restricted settings** from
    its menu and try again. See [Driving the phone](input.md#driving-the-phone). Watching the
    phone with nobody at it needs one more step, from a computer
    ([Screens](screen.md#watching-the-phone-with-nobody-at-it)).

The app needs no account, and nothing past step 2 is asked for at first run: each is a
switch you turn on when you want what it gives.

## From source

With a Rust toolchain:

```sh
git clone https://github.com/garth/ligature-protocol
cd ligature-protocol/impl
cargo build --release -p ligatured -p lpctl -p lpview
../packaging/install.sh target/release
```

On Linux the build needs xkbcommon's development files: `libxkbcommon-dev` on Debian and
Ubuntu, `libxkbcommon-devel` on Fedora, `libxkbcommon` on Arch.

The Android app builds from `impl/android` with the Android SDK and NDK; its
[README](https://github.com/garth/ligature-protocol/blob/main/impl/android/README.md) has
the steps.

## Where things live

| | Linux | macOS | Android |
| --- | --- | --- | --- |
| Binaries | `~/.local/bin` | `~/.local/bin`, the daemon in `~/Applications/Ligature.app` | the app |
| Keys and store | `~/.local/share/ligature` | `~/Library/Application Support/ligature` | the app's private storage |
| Control socket | `$XDG_RUNTIME_DIR/ligature` | `$TMPDIR/ligature` | none |
| Logs | `journalctl --user -u ligatured` | `~/Library/Logs/ligature/ligatured.log` | logcat, tag `ligature` |
| Received files | `XDG_DOWNLOAD_DIR`, else `~/Downloads` | `~/Downloads` | Downloads |

The key file holds your private keys and is readable by your user alone. There is no
configuration file: `ligatured --help` lists the few options (`--data-dir`, `--runtime-dir`,
`--device-name`, `--port`), each also settable through an environment variable, and the
service sets `LIGATURE_PORT=47471`.
