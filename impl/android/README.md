# Ligature for Android

The Android app, begun in milestone 2 and carrying every capability since: the Rust
daemon (`ligatured`) built as a library
(`crates/ligature-android`) and wrapped in a Kotlin app that supplies what Android keeps
from a library: the clipboard, a foreground service, the Wi-Fi multicast lock, the device
name and a screen for the pairing ceremony. LineageOS is the first target: no Google
services, installed by sideloading. Signed with the platform key of a ROM you built
yourself, clipboard sync is automatic in both directions (below); on an official LineageOS
build the phone sends with a tap.

## Build

Needs a JDK (17 or newer), a Rust toolchain with the Android targets, `cargo-ndk`, and the
Android SDK with NDK r27. With [mise](https://mise.jdx.dev) the JDK and Rust come from
`mise.toml` in this directory:

```sh
cd impl/android
mise install                       # JDK 21 and Rust stable
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk --locked
echo "sdk.dir=$HOME/Android/Sdk" > local.properties   # where the SDK is
./gradlew assembleDebug
./gradlew testDebugUnitTest        # the JVM unit tests; kotlinCoverage reports their coverage
```

Gradle runs `cargo ndk` for `arm64-v8a` and `x86_64` (release profile) and then
`uniffi-bindgen` to generate the Kotlin bindings, before compiling the app. The NDK named
in `app/build.gradle.kts` is downloaded by the Android Gradle plugin if it is missing
(`sdkmanager --licenses` must have been accepted). On a Linux host `uniffi-bindgen` links
the daemon for the host, so xkbcommon's development files are needed as for the desktop
build. Without mise, set `rust.cargo` in
`gradle.properties` (or `-Prust.cargo=/path/to/cargo`) if `cargo` is not on `PATH`.

The debug APK is `app/build/outputs/apk/debug/app-debug.apk`:

```sh
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

Each [release](https://github.com/garth/ligature-protocol/releases) carries
`ligature-<version>-android.apk`, built by the release workflow without a key and
then signed with the project's keystore, once the run is approved (ADR 0048); sideload it the
same way. The app's `versionName` is
the workspace version in `impl/Cargo.toml` and its `versionCode` is derived from it: major,
minor, patch and a stage digit (0 for `-alpha`, 1 for `-beta`, 2 for `-rc`, 9 for a
release), so each version installs over the one before it (LP-85, LP-127).
`./gradlew assembleRelease` signs the release APK when `LIGATURE_ANDROID_KEYSTORE`,
`LIGATURE_ANDROID_KEYSTORE_PASSWORD`, `LIGATURE_ANDROID_KEY_ALIAS` and
`LIGATURE_ANDROID_KEY_PASSWORD` name a keystore, and leaves it unsigned otherwise.

## First run

1. Open Ligature once. It asks for notification permission on Android 13 and later and starts
   the node as a foreground service, which from then on starts itself at boot and after an
   update (its notification sits in the silent group and may be swiped away). Allow
   unrestricted battery use when the screen offers it, or Android will stop the node in the
   background.
2. On a device that already has your keys, nothing to do yet. On the phone, tap **Show
   pairing offer**. Send the offer text to that device (**Share** or **Copy**, or scan the
   QR code with anything that can read one) and run there:

   ```sh
   lpctl pair 'ligature:pair/1?…'
   ```

3. Both show a six-digit code. Confirm on both. The phone is now one of your devices and
   every other device learns of it by gossip.

If the phone is your first device, enter your name and tap **Create my keys on this
phone** instead; it then holds your master key and can introduce the others.

## Files

Share any file, or several, to **Send to my devices** and pick one of your connected devices
that receives files; it lands in that device's download folder. A notification shows the
transfer with a progress bar and a **Cancel** action, and becomes a **Sent** or **Received**
notification at the end; tapping a received one opens the file. Files your other devices
send to the phone land in **Downloads**, where the Files app shows them, pending until they
are complete and verified. The phone takes one file at a time and sends up to four at once.
From a desktop, `lpctl files send <phone> <path>...` pushes to the phone and `lpctl files
get <phone> <id>` fetches what it offered (milestone 4).

## Clipboard

Receiving needs nothing: what you copy on your other devices lands on the phone's clipboard
while the node runs. Text and HTML go on the clip itself; an image or a file selection
arrives as content URIs the app serves, and the bytes are fetched from the other device
only when an app pastes them (milestone 5). Files on the clipboard also raise a
notification whose **Save** puts them in Downloads, since few Android apps paste files.
**Receive now** on the main screen asks your other devices for their clipboard. Sending
depends on what Android allows:

- **Without special permission** (any ROM): Android 10 and later let an app read the
  clipboard only while it has focus or is the keyboard. The phone therefore sends on
  request: the **Send clipboard** quick-settings tile, the action on the notification,
  **Send clipboard now** on the main screen, or **Send to my devices** in the share sheet.
  Opening the app also sends what is on the clipboard.
- **With `DriveService` on under Accessibility** (any ROM): the service sees SystemUI's
  clipboard indicator appear, takes the focus for a moment with an invisible window, reads and
  sends. Android shows its toast for each read, a copy within about six seconds of the last
  raises no event and is sent once the indicator has gone, and a clip marked sensitive is
  passed over.
- **Platform-signed build** (a LineageOS you build yourself, or any ROM whose platform key
  you hold): the app declares `android.permission.READ_CLIPBOARD_IN_BACKGROUND`, which is
  granted only to apps signed with the platform certificate. With it every copy is sent as
  it happens. The official LineageOS builds are signed with keys the project keeps, so this
  is not available on them, and no root-free route exists: the permission's only other
  grant is a system-only role. Build the unsigned release APK and sign it with the ROM's
  key:

  ```sh
  ./gradlew assembleRelease
  apksigner sign --key platform.pk8 --cert platform.x509.pem \
    --out ligature-platform.apk app/build/outputs/apk/release/app-release-unsigned.apk
  adb install -r ligature-platform.apk
  ```

  `platform.pk8` and `platform.x509.pem` are the keys the ROM was signed with
  (`build/make/target/product/security/` in a self-built tree, or the keys made with
  `make_key`). The main screen reports "automatic (background read allowed)" when the
  permission is held.

## Touchpad

Once a desktop of yours that accepts input is connected (a Linux machine or a Mac),
the main screen shows a Touchpad card with a button per desktop. Tapping one opens the
touchpad: one finger moves the pointer, a tap clicks, a touch held still presses and drags
until the finger lifts, two fingers scroll, and the field at the bottom types what the
phone's keyboard produces, with Backspace, Enter and right-click buttons. The pointer starts
in the middle of the desktop's screen. Done or Back ends the drive and lifts every key and
button on the desktop; so does the desktop or the connection going away. The phone is driven
in turn while `DriveService` is on under Accessibility, the only way Android lets an app
inject (chapter 08).

## Screen

A desktop of yours that shares its screen (a Linux machine with ffmpeg, or a Mac) shows
on the main screen as a Watch button. Watching shows its primary display at its shape;
touching the picture drives it: a tap clicks where it lands, a drag moves the pointer
there, a touch held still then dragged drags with the button down, two fingers scroll,
and the field types. Done or Back ends the watch.

The phone shares its own screen when a desktop asks (`lpview` or `lpctl screen start`
there). Android asks every time: the app opens its dialog at once if it is in front or
`DriveService` is on (an accessibility service may start activities from the background), and
otherwise posts a notification to tap. A request nobody answers is withdrawn after a minute and
`ScreenConsentActivity` closes the dialog with `finishActivity`. Choose **Entire screen** in the
dialog, since it defaults to a single app. The owner's
`adb shell appops set org.ligatureprotocol.android PROJECT_MEDIA allow` makes the dialog answer
itself, so a share starts with nobody at the phone; the Remote control card reads that app op.
While the share runs, Android's cast indicator shows and the app's notification has **Stop
sharing**; stopping the cast from the quick settings ends it too. `ScreenWake` lights the
screen for a drive or a share (`TURN_SCREEN_ON` on Android 14 and later).

## Cameras

The **Cameras** card (milestone 10) appears when a device of yours shares a camera, shows a
cast or presents one. **Watch** opens a device's camera on the watch screen, without touch.
The phone shares its own cameras only after **Allow the camera** on that card, where Android
asks for the camera and the microphone; until then the node is told it shares none. Then a
device can start one itself, and the card casts one: **Use as** a device's webcam where
that device presents, **Show on** it where it shows casts.

`CameraShareService` points Camera2 at the H.264 encoder's input surface and reads the
microphone into the Opus encoder. Android starts a foreground service of the camera type
only for an app the user can see, so a request goes through `CameraStartActivity`, opened
at once while the app is in front or `DriveService` is on and otherwise from a notification
to tap. The picture is the sensor's, which lies along the phone's long side, so the phone is
turned on its side to be a webcam. Android has no camera an app can offer to other apps, so
the phone never presents one.

## Where things are

| | |
| --- | --- |
| Node, keys, store | `files/ligature/` in the app's private storage (`keys.cbor` 0600, `store.sqlite`) |
| Logs | logcat, tag `ligature` |
| Device name | the name under Settings → About phone, else the model |
| Service | `NodeService`, foreground type `connectedDevice`, started at boot, after an update and when the app opens; a failed start is retried |
| Being driven | `DriveService`, an accessibility service the user turns on; the node's `HostInput` translates events into `DriveAction`s |
| Bindings | generated into `app/build/generated/uniffi/`, never committed |
