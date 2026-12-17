# ChillMic

Offline AI noise suppression for your microphone. Open source, no account, no
cloud, no GPU required. An alternative to Krisp / NVIDIA Broadcast.

Powered by [DeepFilterNet3](https://github.com/Rikorose/DeepFilterNet).

> Status: early prototype (desktop app + CLI). Windows first; Linux and macOS planned.

## How it works

```
real mic ──► ChillMic (DeepFilterNet3, 48 kHz, 10 ms frames) ──► virtual cable ──► Zoom / Discord / Meet / OBS
```

Windows has no user-mode way to create a microphone, so v0 writes the clean
audio into a virtual cable you install once (for example
[VB-CABLE](https://vb-audio.com/Cable/)). Other apps then use the cable's
recording side ("CABLE Output") as their microphone. See
[docs/riset-driver.md](docs/riset-driver.md) for the driver plan.

## Install (Windows)

Download from [Releases](https://github.com/steavengalang/ChillMic/releases):

- `ChillMic-<version>-setup.exe`: installer. Per user, no admin prompt, adds a
  Start menu entry and an uninstaller.
- `ChillMic-<version>-windows-x64.zip`: portable, just unzip and run
  `chillmic-app.exe`.

Both include the CLI (`chillmic.exe`). Checksums are in `SHA256SUMS.txt`.
The binaries are not code-signed yet, so Windows SmartScreen may warn on first
run ("More info", then "Run anyway").

You also need a virtual audio cable once (see below).

## Desktop app

Build from source instead:

```powershell
cargo build --release
.\target\release\chillmic-app.exe
```

Pick your microphone and the virtual cable, press the power button, then choose
the cable's recording side ("CABLE Output" for VB-CABLE) as the microphone in
your call app.

- Voice check (header button): record 6 seconds, then switch between the
  original and the cleaned version while it plays. Works before any virtual
  cable is installed.
- Reduction knob: drag or scroll; double-click for max. Applies live.
- Bypass: send the raw mic to compare.
- Closing the window while ChillMic is on hides it to the system tray, so your
  call keeps working. The tray menu turns it on/off or quits.
- "Start with Windows" launches ChillMic hidden in the tray at login.
- English and Bahasa Indonesia (EN / ID switch).
- Settings are saved.

Flags: `--minimized` (start in the tray), `--on` (start cleaning right away), `--voice-check` (open the voice check),
`--output <name>` (pick the output device by name).

The interface is a single "channel strip" module scaled to the window; see
[DESIGN.md](DESIGN.md).

## CLI

```powershell
# list devices (virtual cables are tagged)
.\target\release\chillmic.exe list

# clean the default mic into the first virtual cable found
.\target\release\chillmic.exe run

# pick devices by name, keep some ambience (max 30 dB reduction)
.\target\release\chillmic.exe run --input "Realtek" --output "CABLE Input" --atten 30

# denoise a 48 kHz WAV file
.\target\release\chillmic.exe file noisy.wav clean.wav

# measure CPU cost without audio devices
.\target\release\chillmic.exe bench
```

## Layout

- `crates/chillmic-core`: model wrapper, resampler, device discovery, real-time pipeline
- `crates/chillmic`: CLI
- `crates/chillmic-gui`: desktop app (egui), binary `chillmic-app`
- `installer/`: Inno Setup script and packaging script
- `assets/`: app icon

## Releasing

Bump `version` in the root `Cargo.toml`, commit, then push a matching tag:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

The `Release` workflow builds, tests, packages the installer and zip, and
publishes a GitHub release. To package locally (needs
[Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```powershell
cargo build --release
.\installer\package.ps1 -Version 0.1.0
```

Output goes to `target\dist`.

## Notes

- `deep_filter` comes from git (the crates.io release lacks the `tract`
  runtime). `tract-*` is pinned to 0.21.4 because newer 0.21.x moved to
  ndarray 0.16 and breaks libDF.
- The model runs on its own thread; audio callbacks only touch lock-free ring
  buffers. Output buffer is capped (`--max-buffer-ms`) to stop latency creeping
  up when the mic and cable clocks drift.

## License

MIT OR Apache-2.0. DeepFilterNet is MIT/Apache-2.0.
