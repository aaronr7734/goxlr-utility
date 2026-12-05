# GoXLR Utility, with fixes

This is a fork of the [GoXLR Utility](https://github.com/GoXLR-on-Linux/goxlr-utility), the
unofficial tool for configuring and controlling a TC-Helicon GoXLR or GoXLR Mini. It adds fixes to
the sampler, to sample recording, and to the spoken button announcements. Most were made on and for
macOS, but several apply on every system.

Everything else is the GoXLR Utility as the project publishes it. For its features, documentation,
and support, see the
[project's README](https://github.com/sg448/goxlr-utility/blob/local-changes/README.md). Its
download links lead to the official releases, which don't include these fixes.

## What's different

### On every system

- **Announcements speak through your screen reader.** The spoken button announcements now use
  [Prism](https://github.com/ethindp/prism), which speaks through the screen reader you're running,
  such as JAWS, NVDA, or Orca, with its own voice and settings, and through a speech engine when
  none is running. On macOS, Apple's speech engine is used unless you choose otherwise (see
  "Settings"). This replaces Tolk, which no longer builds with current Rust.
- **No click at the end of a sample.** The last 10 milliseconds fade out, so a sample which stops
  part way through a sound no longer ends with a click.
- **A press right at the end of a sample is no longer lost.** It restarts the sample, as a press
  any earlier does. The project's
  [issue 273](https://github.com/GoXLR-on-Linux/goxlr-utility/issues/273) describes this fault on
  Windows.
- **No click each time round a loop with a stop point.** Playback used to run past the stop point
  before going back to the start.
- **A recording starts where the sound does.** Recording begins once the sound passes a loudness
  of -45 (momentary), so there is no silence at the front.
- **Gap-free looped samples.** This is the project's own fix, which this fork includes ahead of its
  next release.

### On macOS only

- **No delay at the start of a sample.** The output device is found once, when the daemon starts,
  rather than on every play.
- **No clicks when a sample starts, ends, restarts, or stops.** The output is left running between
  samples instead of being opened and closed each time, and a sample restarted or stopped part way
  fades out over a few milliseconds.
- **Fewer dropouts.** Audio is handed to macOS 256 frames at a time instead of 64, which macOS
  sometimes couldn't keep up with.
- **The Mac still sleeps on battery.** While the sample output runs, macOS won't sleep when idle,
  so it is closed when the GoXLR is unplugged.
- **Sample recording works.** The app didn't tell macOS why it uses the microphone, so macOS
  refused the daemon every input without asking. Recordings came out silent and the daemon threw
  them away. Step 6 of the install below adds the explanation to the official app, and macOS
  then asks once for permission. Packages built from the fork include it already.
- **Clearer spoken announcements.** Speech runs at a rate of 0.8 rather than the maximum, in the
  Eloquence Reed voice at full volume, and the first announcement isn't delayed. If Reed isn't
  available, macOS's default voice is used. All of this can be changed; see "Settings" below.

## Status

Built and tested on macOS 27.2.1 on Apple Silicon, with a full-size GoXLR. The sample playback
changes were checked by recording what the daemon plays and measuring it, and then by ear. Nothing
has been tested on Linux, Windows, or Intel Macs.

GitHub checks every change on Linux, macOS, and Windows: the fork builds on all three and passes
the project's formatting and style checks. That shows it builds; it doesn't show it works there.

The fork follows the project's version 1.2.4, with its later unreleased changes up to
September 2026.

## Installing on macOS

The fork replaces only the daemon, the program which runs in the background inside the GoXLR
Utility app. Everything else is the official app.

1. Install the official
   [GoXLR Utility 1.2.4](https://github.com/GoXLR-on-Linux/goxlr-utility/releases/tag/v1.2.4),
   using the package for your Mac (`m1` for Apple Silicon, `intel` for Intel), and check that it
   works.
2. Install what the build needs, with [Homebrew](https://brew.sh):

   ```sh
   brew install rust libusb pkgconf cmake
   ```

   CMake builds Prism, the speech library, into the daemon.

3. Build the daemon:

   ```sh
   git clone https://github.com/sg448/goxlr-utility.git
   cd goxlr-utility
   LIBUSB_STATIC=1 cargo build --release --all-features -p goxlr-daemon
   ```

   `LIBUSB_STATIC=1` builds libusb into the daemon, as in the official one, so that it doesn't
   depend on Homebrew's copy.
4. Stop the running daemon:

   ```sh
   curl -s -X POST -H 'Content-Type: application/json' -d '{"Daemon":"StopDaemon"}' http://localhost:14564/api/command
   ```

5. From the same folder, swap in the new daemon, keeping the official one beside it:

   ```sh
   APP="/Applications/GoXLR Utility.app/Contents/MacOS"
   sudo mv "$APP/goxlr-daemon" "$APP/goxlr-daemon.official"
   sudo cp target/release/goxlr-daemon "$APP/goxlr-daemon"
   ```

   The `mv` line is what keeps the official daemon. Leave it out when the daemon in the app is
   already one you built from this fork, or the official one beside it would be overwritten.
6. Let the app ask for the microphone, which sample recording needs. The official app doesn't
   say why it uses the microphone, so macOS refuses it without asking. Add the explanation and
   sign the app again:

   ```sh
   PLIST="/Applications/GoXLR Utility.app/Contents/Info.plist"
   sudo /usr/libexec/PlistBuddy -c "Add :NSMicrophoneUsageDescription string 'GoXLR Utility records from the GoXLR Sampler input when you hold a sample button.'" "$PLIST"
   sudo codesign -f -s - "/Applications/GoXLR Utility.app"
   ```

   PlistBuddy says the entry already exists if this was done before; that's fine. Reinstalling
   the official app removes it.
7. Open the GoXLR Utility app, which starts the daemon again. macOS sometimes refuses the first
   start after a program file has changed; if the daemon doesn't start, wait ten seconds and open
   the app again. When macOS asks whether GoXLR Utility may use the microphone, allow it.
8. Check that the daemon in the app is the one you built, and that it's running:

   ```sh
   cmp target/release/goxlr-daemon "$APP/goxlr-daemon" && echo "The fork's daemon is installed."
   pgrep -fl "GoXLR Utility.app/Contents/MacOS/goxlr-daemon"
   ```

Installing or updating the official app puts the official daemon back. To use the fork again after
that, swap the daemon in again, built from a version of the fork which matches the app.

### Going back to the official daemon

Stop the daemon as in step 4, put the official one back, and open the app:

```sh
APP="/Applications/GoXLR Utility.app/Contents/MacOS"
sudo mv "$APP/goxlr-daemon.official" "$APP/goxlr-daemon"
```

Reinstalling the official package does the same.

## Settings

The new defaults are built in, and none of them appear in the app. Each can be replaced by an
environment variable, which the daemon reads when it starts:

- `GOXLR_TTS_RATE`, default `0.8`: the speech rate for Apple's speech engine. Higher is faster.
- `GOXLR_TTS_VOICE`, default `Reed (en-US)`: the voice for Apple's speech engine, as a name, a
  name with its language, or an Apple voice identifier such as `com.apple.eloquence.en-US.Reed`.
- `GOXLR_TTS_BACKEND`: what to speak through, by Prism's name for it, such as `VoiceOver`, or
  `best` for your screen reader whenever one is running. Without it, macOS uses Apple's speech
  engine and other systems use `best`.
- `GOXLR_RECORD_THRESHOLD_DB`, default `-45`: how loud a sound must be to start a recording.

To try a value, set it for the login session, then stop the daemon (step 4) and open the app:

```sh
launchctl setenv GOXLR_TTS_RATE 0.7
```

That lasts until you log out.

## Other systems

The fixes listed under "On every system" are in code shared by all systems, so a build for Linux
or Windows includes them. Follow the "Building" section of the project's README. Building Prism
also needs CMake and a recent compiler with C++23 support, and on Linux the D-Bus development
files (`libdbus-1-dev` on Debian and Ubuntu). They have only been tested on macOS.

## More detail

[LOCAL-CHANGES.md](https://github.com/sg448/goxlr-utility/blob/local-changes/LOCAL-CHANGES.md)
holds the working notes: every change and why it was made, how the sample output works, how the
changes were tested without listening, and the pitfalls met along the way. Each change is also a
commit of its own, with its reason in the commit message.

## Reporting problems

Please report problems with this fork in
[its issues](https://github.com/sg448/goxlr-utility/issues), not to the GoXLR Utility project,
unless they also happen with the official release.

## Contributing and license

Contributions are welcome under this fork's
[AI policy](https://github.com/sg448/goxlr-utility/blob/local-changes/AI_POLICY.md). The GoXLR
Utility is released under the
[MIT license](https://github.com/sg448/goxlr-utility/blob/local-changes/LICENSE), and this fork
keeps it.
