# Local changes

This branch, `local-changes`, is the official GoXLR Utility with a handful of changes to the
daemon for one Mac. The daemon built from it replaces the official one inside the installed app.
Everything else in the app is the official release.

- **Based on:** the `v1.2.4` tag, with the project's `main` branch merged in as it stood on
  2026-09-18 (`49ab4e43`). That brings two of the project's daemon changes which aren't in a
  release yet: gap-free looped samples, and the sampler bank colour fix. It also brings a
  `goxlr-client` command for switching sampler banks, which isn't installed, as only the daemon
  is swapped. It still reports version 1.2.4.
- **Installed as:** `/Applications/GoXLR Utility.app/Contents/MacOS/goxlr-daemon`, with the
  official daemon kept beside it as `goxlr-daemon.official`.
- **Remotes:** `upstream` is the project. `origin` is the public fork,
  <https://github.com/sg448/goxlr-utility>, where this branch is pushed and is the default branch.
  The private copy this branch was kept in until 2026-12-02 has been deleted; everything in it is
  in the fork.
- **AI policy:** `AI_POLICY.md` is this fork's own, in place of the project's since 2026-12-02.
  When merging the project's newer code, keep ours if theirs has changed.
- **README for visitors:** `.github/README.md` is what GitHub shows on the fork's front page,
  ahead of the project's `README.md`, which stays untouched. When a change is added or the fork
  moves to a new version, update its lists, its "Status" section, and its install steps to match.

Read this file through before updating, rebuilding or reinstalling the app. Running the official
installer puts the official daemon back, and the changes below are gone until the daemon is built
and swapped in again.

## The changes

Each is a commit of its own, with the reason in its message.
`git log --first-parent --no-merges v1.2.4..local-changes` lists them, leaving out the project's
own commits which came in with the merge.

### Speech (the buttons that speak)

- **Spoken through Prism.** The daemon speaks through
  [Prism](https://github.com/ethindp/prism), by way of the `prismer` crate, instead of the `tts`
  crate and its Windows backend, Tolk. Prism speaks through the user's screen reader when one is
  running, and a speech engine otherwise: on Windows JAWS, NVDA, System Access, and others; on
  macOS VoiceOver or AVSpeech; on Linux Orca, Speech Dispatcher, or Spiel. Tolk no longer built
  with Rust 1.100 (see "GitHub's build check" below). Prism is built from source into the daemon,
  which needs CMake. Its objects must stay on the thread which made them, so speech has a thread
  of its own, which the service hands each message to.
- **AVSpeech on macOS.** macOS uses AVSpeech, chosen explicitly, so that VoiceOver doesn't take
  over when it is running; `GOXLR_TTS_BACKEND` changes that (see "Settings"). Speech engines are
  set to full volume, which Prism doesn't default to. Screen readers keep their own settings.
- **Rate.** macOS speech ran at its maximum rate, which can't be understood with current voices.
  It now runs at 0.8.
- **Voice.** With no voice chosen, macOS falls back to a voice other than the system one. The
  daemon now chooses Eloquence Reed, in US English.
- **No delay on the first thing spoken.** The voice is loaded as the daemon starts, by saying a
  word at no volume.

The switch to Prism was checked on 2026-12-02 by rendering the same sentence to memory with the
old settings (AVSpeechSynthesizer, Reed, rate 0.8, volume 1, pitch 1) and through Prism as the
daemon configures it: the two matched sample for sample, apart from a 5ms fade-in which Prism adds
when rendering to memory only. Live speech hands the utterance straight to AVSpeechSynthesizer.

### Sample playback

- **No delay at the start of a sample.** The output device was searched for on every play, which
  took around 300ms. It is now found once, as the daemon starts, and remembered.
- **A press right at the end of a sample is no longer lost.** It restarts the sample, as a press
  any earlier does.
- **No click at the end of a sample.** Three things caused one:
  - A sample which stops part way through a sound. The last 10ms now fade out.
  - The output stream being opened and closed for every sample. It is now left running, playing
    silence, and used again for the next sample. See "How the sample output works" below.
  - Audio being asked for 64 frames at a time, which macOS sometimes couldn't be given in time.
    It is now 256.
- **No click when a sample is restarted or stopped part way.** What is playing fades out over a
  few milliseconds instead of jumping or being cut off.
- **No click each time round a loop with a stop point.** Playback ran on past the stop point by up
  to a packet (about 24ms), so a loop went back to the start from part way through a sound. What's
  beyond the stop point is now dropped. The project's loop fix has the same fault.
- **The Mac can sleep again once the GoXLR is unplugged.** While the sample output runs, macOS
  won't sleep when idle. It is now closed when the GoXLR disconnects, so on battery the Mac sleeps
  as set. See "How the sample output works" below.

### Recording a sample

- **A recording starts where the sound does.** Recording begins once the sound passes -45
  (momentary loudness), so there is no silence at the front, whatever the advance buffer is set to.

## Settings

The defaults are built in. None of these appear in the app's interface. Each can be replaced by
an environment variable, which the daemon reads when it starts:

- `GOXLR_TTS_RATE`, default `0.8`: the AVSpeech speech rate. Higher is faster.
- `GOXLR_TTS_VOICE`, default `Reed (en-US)`: the AVSpeech voice, as a name, a name with its
  language, or an Apple voice identifier such as `com.apple.eloquence.en-US.Reed`, from which the
  name and language are taken.
- `GOXLR_TTS_BACKEND`: the Prism backend to speak through, by name (such as `VoiceOver` or
  `AVSpeech`), or `best` for the user's screen reader when one is running and a speech engine
  otherwise. Without it, macOS uses AVSpeech and other systems use `best`.
- `GOXLR_RECORD_THRESHOLD_DB`, default `-45`: how loud a sound must be to start a recording.

To try a value, set it for the login session and restart the daemon:

```sh
launchctl setenv GOXLR_TTS_RATE 0.7
launchctl kickstart -k gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility
```

That lasts until logout. To keep a value, change the default in the code (`daemon/src/tts.rs`,
`audio/src/recorder.rs`), commit, and rebuild.

When speech is first used the daemon's log records the backend it chose, as `TTS backend: ...`,
and on AVSpeech the voice and rate, as `TTS voice: Reed (en-US), rate: 0.8`.

## Build and install

One command does all of it:

```sh
goxlr-install-daemon
```

It is one of the personal tools, `~/dev/tools/goxlr/install_daemon.py`, with its tests beside it.
That file is the reference for the exact steps. In order, it:

1. Refuses to go on unless this folder is on `local-changes` with nothing uncommitted.
2. Builds the daemon with `LIBUSB_STATIC=1 cargo build --release --all-features -p goxlr-daemon`.
   That needs Homebrew's `rust`, `libusb`, and `cmake` (for Prism, which is built into the
   daemon). `LIBUSB_STATIC=1` builds libusb into the daemon, as
   the official one has it. Without it the daemon depends on Homebrew's copy.
3. Checks the build: the same version as the app, containing the changes, and not depending on
   Homebrew.
4. Swaps it into the app, keeping the official daemon beside it as `goxlr-daemon.official`. The
   app's folder belongs to root, so it asks for an administrator's password, which means a
   person has to run it in Terminal.
5. Restarts the daemon through launchd and waits for it to answer.
6. Puts the interface back in the browser and logging back to `Info` if either has changed.
7. Offers to delete the `target` folder, 2 to 3GB which only the next build needs.

`goxlr-install-daemon --dry-run` does steps 1 to 3 and says what the rest would do.

## Go back to the official daemon

```sh
goxlr-install-daemon --official
```

## Move to a new official version

1. Download the Apple Silicon installer (`goxlr-utility-macos-<version>-m1.pkg`) from
   <https://github.com/GoXLR-on-Linux/goxlr-utility/releases> and run it.
2. Restart the daemon and see that the new version is running. See the pitfalls below: the
   installer changes one setting, and the old daemon can get stuck.

   ```sh
   launchctl kickstart -k gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility
   curl -s http://localhost:14564/api/get-devices
   ```

   In what comes back, `config.daemon_version` is the version.
3. Bring the changes onto the new version, by merging so that the history on the private copy
   isn't rewritten:

   ```sh
   git fetch upstream --tags
   git merge v<version>
   ```

   Where the project has since made one of these changes itself, drop ours. Update "Based on" at
   the top of this file, and commit.
4. Run `goxlr-install-daemon`. Until the merge is done it refuses, because the build and the app
   are different versions. If the installer left the old version's `goxlr-daemon.official`
   behind, the tool replaces it with the new official daemon.
5. Test by ear: a speaking button, a sample played to its end several times, a sample restarted
   part way, and a new recording. If any pad loops, a looped sample too. Most of this can first
   be measured without listening; see "Testing without listening" below.
6. Push.

## Pitfalls

- **Stop and start the daemon through launchd only,** with
  `launchctl kickstart -k gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility`. A plain `kill` or
  `pkill` leaves the daemon half shut down and still holding its socket. If that happens,
  `kill -KILL` it, then `kickstart`. To keep it stopped for a while, as for an update of
  Loopback's audio plug-in or to run a test build in its place, use
  `launchctl bootout gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility`, and afterwards
  `launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.github.goxlr-on-linux.goxlr-utility.plist`.
- **Every start of the daemon loads the saved profile.** Volumes changed since the profile was last
  saved go back to the saved ones, and the motorized faders move to match. They settle within a
  step or two of where they're sent.
- **The first start after the daemon file changes is rejected by macOS** (the crash report says
  "Code Signature Invalid" and "Launch Constraint Violation"). launchd tries again about ten
  seconds later and that start works. Wait for it before deciding anything is wrong.
- **The installer sets the interface to open in the app.** To put it back in the browser:

  ```sh
  curl -s -X POST -H 'Content-Type: application/json' -d '{"Daemon":{"SetActivatorPath":null}}' http://localhost:14564/api/command
  ```

- **A failed start turns on debug logging.** To put it back:

  ```sh
  curl -s -X POST -H 'Content-Type: application/json' -d '{"Daemon":{"SetLogLevel":"Info"}}' http://localhost:14564/api/command
  ```

- **`goxlr-client` on the command line** is a link in `~/.local/bin` to the copy inside the app.
  It keeps working as long as the app stays where it is.
- **Settings, profiles, samples and logs** are in
  `~/Library/Application Support/org.GoXLR-on-Linux.GoXLR-Utility`. Neither the installer nor the
  swap touches them.

## How the sample output works

On this Mac the sampler's devices, `Sample` (playback) and `Sampler` (recording), are Loopback
virtual devices, which pass their audio on to the mixer.

The daemon opens its stream to `Sample` the first time a sample is played, and from then on
leaves it running until the GoXLR disconnects. So while the GoXLR is connected, the `Sample`
device shows as in use, and `pmset -g assertions` lists coreaudiod keeping the Mac from sleeping
when idle on its account. That matters only on battery, as sleep on power is set to never. A
sample still playing when the GoXLR disconnects has its stream closed when it finishes. If the
stream stops asking for audio, for instance because the device went away, the next sample opens
a new one.

If clicks or dropouts come back, macOS records what the audio system saw. This lists the
overloads logged against streams in the last hour, and there should be none while samples play:

```sh
/usr/bin/log show --last 1h --style compact --predicate 'process == "coreaudiod" AND eventMessage CONTAINS "io_frame_counter"'
/usr/bin/log show --last 1h --style compact --predicate 'process == "goxlr-daemon" AND eventMessage CONTAINS "skipping cycle"'
/usr/bin/log show --last 1h --style compact --predicate 'process == "coreaudiod" AND eventMessage CONTAINS "client timeout"'
```

Before these changes there was one at the start and one at the end of every sample played.

One rare dropout remains unexplained. On 2026-12-01, about 45 seconds of continuous looping had
one 5ms gap, part way through a pass, and coreaudiod logged "Overload possibly due to client
timeout" at that moment, which only the last command above finds. It couldn't be made to happen
again: 90 seconds of looping on the same code, with the Mac loaded by 24 busy processes, gave
none. The suspects were the ring buffer between the player and the output, which takes a lock on
every read (the `rb` crate), and the test's own recorder, a client of the same device writing
into fresh memory. Rust's locks on macOS lend the waiting thread's priority to the one holding
the lock, which makes the first less likely. If dropouts are ever heard, a lock-free ring buffer
such as `rtrb` would rule that one out.

## Testing without listening

The changes were checked on 2026-12-01 by recording what the daemon plays and measuring it:

- **Record the `Sample` device itself.** Being a Loopback pass-through, it hands back whatever is
  played into it, before the GoXLR, so the GoXLR's Sample volume can be set to 0 meanwhile and
  nobody hears the test. Record it through a Core Audio IOProc on the device, and check that the
  device's sample clock never jumps between blocks. ffmpeg's `avfoundation` input drops blocks
  from this device, about one in twelve, which looks exactly like clicks and gaps.
- **Use a plain tone as the sample.** A 440 Hz sine at half scale: any step between neighbouring
  samples larger than the tone can make is a click, and silence inside a loop is a gap. One
  220.25 cycles long ends near a peak, so without the end fade it ends with a click (the control
  case). One exactly 220 cycles long loops seamlessly when nothing goes wrong.
- **Press pads over HTTP.** `PlayNextSample` and `StopSamplePlayback` sent to `/api/command` take
  the same path through the daemon as a button press does, for "play next" pads. A loop can only
  be started by a button press, so loops were tested by driving `goxlr_audio::player::Player`
  from a small program built as an example in the `audio` crate.
- **Run the test build in place of the installed daemon,** from `target/release`, with
  `--log-level debug --disable-tray true`. The option sets the level for that run only. Test
  samples have to be inside the samples folder; the profile is saved only when asked, so pads
  set up for a test are gone when the installed daemon loads the profile again.

## GitHub's build check

The project's `Build & Test` workflow (`cargo check`, `cargo fmt --check`, and a strict
`cargo clippy` on Linux, macOS, and Windows) was run once on 2026-12-02, on this branch and, as a
control, on the project's `main`. Both gave the same results:

- Linux and macOS build, and the formatting check passes.
- The clippy step fails on two lines of the project's own code, which a newer clippy flags:
  `daemon/src/profile.rs` (Linux) and `audio/src/cpal/cpal_config.rs` (macOS). They are left as
  they are, to keep merges simple; the project is likely to fix them itself.
- On Windows, `tolk-sys` 0.2.2 (pulled in by the `tts` crate's `tolk` feature) fails to build,
  before any of the project's code is reached. Its build script finds the folder for finished
  programs by going three folders up from its `OUT_DIR`, and copies Tolk's DLLs there and into an
  `examples` folder beside it. Rust 1.100 nests build-script folders one level deeper
  (`build/tolk-sys/<hash>/out` rather than `build/tolk-sys-<hash>/out`), so it lands in the wrong
  folder, the `examples` folder isn't there, and the copy fails ("The system cannot find the path
  specified"). The project's last successful run, on 2026-09-18, used Rust 1.98.1. `tolk-sys` was
  last released in 2020. Replacing `tts` and Tolk with Prism (<https://github.com/ethindp/prism>,
  through the `prismer` crate) is planned; that removes `tolk-sys` altogether.

Every run would fail for these reasons, and GitHub emails the owner each time, so GitHub Actions
is switched off for the whole fork (Settings, Actions, General). Switching off single workflows
didn't last: the next push turned `Build & Test` back on. The two release workflows are also
switched off individually. To recheck, switch Actions on there, then push the branch under a
temporary name and delete that branch afterwards.

## Upstream

Nothing here has been offered to the project. Read its `AI_POLICY.md` before offering any of it,
or before writing to its maintainers. The project's issue 273 (2026-11-14, Windows) reports the
fault fixed by "A press right at the end of a sample is no longer lost", traced to the same cause.
