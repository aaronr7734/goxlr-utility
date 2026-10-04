# Local changes

This branch, `local-changes`, is the official GoXLR Utility with a handful of changes to the
daemon for one Mac. The daemon built from it replaces the official one inside the installed app.
Everything else in the app is the official release.

- **Based on:** the `v1.2.4` tag.
- **Installed as:** `/Applications/GoXLR Utility.app/Contents/MacOS/goxlr-daemon`, with the
  official daemon kept beside it as `goxlr-daemon.official`.
- **Remotes:** `upstream` is the project, `origin` is a private copy holding this branch.

Read this file through before updating, rebuilding or reinstalling the app. Running the official
installer puts the official daemon back, and the changes below are gone until the daemon is built
and swapped in again.

## The changes

Each is a commit of its own, with the reason in its message. `git log v1.2.4..local-changes`
lists them.

### Speech (the buttons that speak)

- **Rate.** macOS speech ran at its maximum rate, which can't be understood with current voices.
  It now runs at 0.8.
- **Voice.** With no voice chosen, macOS falls back to a voice other than the system one. The
  daemon now chooses Eloquence Reed.
- **No delay on the first thing spoken.** The voice is loaded as the daemon starts, by saying a
  word at no volume.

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

### Recording a sample

- **A recording starts where the sound does.** Recording begins once the sound passes -45
  (momentary loudness), so there is no silence at the front, whatever the advance buffer is set to.

## Settings

The defaults are built in. None of these appear in the app's interface. Each can be replaced by
an environment variable, which the daemon reads when it starts:

- `GOXLR_TTS_RATE`, default `0.8`: the speech rate. Higher is faster.
- `GOXLR_TTS_VOICE`, default `com.apple.eloquence.en-US.Reed`: a voice's identifier or its name.
- `GOXLR_RECORD_THRESHOLD_DB`, default `-45`: how loud a sound must be to start a recording.

To try a value, set it for the login session and restart the daemon:

```sh
launchctl setenv GOXLR_TTS_RATE 0.7
launchctl kickstart -k gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility
```

That lasts until logout. To keep a value, change the default in the code (`daemon/src/tts.rs`,
`audio/src/recorder.rs`), commit, and rebuild.

When speech is first used the daemon's log records the voice and rate it chose, as
`TTS voice: ..., rate: ...`.

## Build

Needs Homebrew's `rust` and `libusb`.

```sh
cd ~/dev/external/goxlr/goxlr-utility
LIBUSB_STATIC=1 cargo build --release --all-features -p goxlr-daemon
```

`LIBUSB_STATIC=1` builds libusb into the daemon, as the official one has it. Without it the
daemon depends on Homebrew's copy. Check with:

```sh
otool -L target/release/goxlr-daemon | grep -ci homebrew    # must print 0
target/release/goxlr-daemon --version
```

A first build takes a few minutes and leaves a `target` folder of 2 to 3GB, which can be deleted
once the daemon is installed.

## Install

The app's folder belongs to root, so this needs an administrator's password. It keeps the
official daemon as `goxlr-daemon.official` the first time, and afterwards only replaces the
changed one:

```sh
sudo sh -c "cd '/Applications/GoXLR Utility.app/Contents/MacOS' && { [ -e goxlr-daemon.official ] && rm -f goxlr-daemon || mv goxlr-daemon goxlr-daemon.official; } && cp '$HOME/dev/external/goxlr/goxlr-utility/target/release/goxlr-daemon' goxlr-daemon && chown root:admin goxlr-daemon && chmod 755 goxlr-daemon && echo Swap complete"
```

Then restart the daemon and check it:

```sh
launchctl kickstart -k gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility
curl -s http://localhost:14564/api/get-devices
```

In what comes back, `config.daemon_version` is the version, `config.log_level` should be `Info`,
`config.activation.active_path` should be `null` (the interface opens in the browser), and
`mixers` should hold the mixer with its profile.

## Go back to the official daemon

```sh
sudo sh -c "cd '/Applications/GoXLR Utility.app/Contents/MacOS' && [ -e goxlr-daemon.official ] && rm -f goxlr-daemon && mv goxlr-daemon.official goxlr-daemon && echo Official daemon restored"
launchctl kickstart -k gui/$(id -u)/com.github.goxlr-on-linux.goxlr-utility
```

## Move to a new official version

1. Download the Apple Silicon installer (`goxlr-utility-macos-<version>-m1.pkg`) from
   <https://github.com/GoXLR-on-Linux/goxlr-utility/releases> and run it.
2. Restart the daemon with the `launchctl kickstart` line above, and check it as above. See the
   pitfalls below: the installer changes one setting, and the old daemon can get stuck.
3. Look in the app's `Contents/MacOS` folder. If `goxlr-daemon.official` is still there it is the
   old version's, so delete it, or the install step above would keep it and throw away the new
   official daemon.
4. Bring the changes onto the new version, by merging so that the history on the private copy
   isn't rewritten:

   ```sh
   git fetch upstream --tags
   git merge v<version>
   ```

   Where the project has since made one of these changes itself, drop ours. Update "Based on" at
   the top of this file.
5. Build, install, restart and check, as above. Then test by ear: a speaking button, a sample
   played to its end several times, a sample restarted part way, and a new recording.
6. Commit and push.

## Pitfalls

- **Stop and start the daemon through launchd only.** `launchctl kickstart -k` as above. A plain
  `kill` or `pkill` leaves the daemon half shut down and still holding its socket. If that
  happens, `kill -KILL` it, then `kickstart`.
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
leaves it running. So the `Sample` device shows as in use for as long as the daemon runs. If the
stream stops asking for audio, for instance because the device went away, the next sample opens
a new one.

If clicks or dropouts come back, macOS records what the audio system saw. This lists the
overloads logged against streams in the last hour, and there should be none while samples play:

```sh
/usr/bin/log show --last 1h --style compact --predicate 'process == "coreaudiod" AND eventMessage CONTAINS "io_frame_counter"'
/usr/bin/log show --last 1h --style compact --predicate 'process == "goxlr-daemon" AND eventMessage CONTAINS "skipping cycle"'
```

Before these changes there was one at the start and one at the end of every sample played.

## Upstream

Nothing here has been offered to the project. Read its `AI_POLICY.md` before offering any of it,
or before writing to its maintainers.
