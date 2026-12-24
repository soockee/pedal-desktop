# pedal-desktop

A guitar pedalboard for Windows: drive, tremolo, delay and flanger in a row, with knobs you can turn while playing.

It is written in Rust with [Tauri](https://tauri.app). The effects come from [pedal-rs](https://github.com/soockee/pedal-rs), where they also run on an ESP32, and the sound goes through [record-rs](https://github.com/soockee/record-rs).

## Use

You need 64-bit Windows and an audio interface with an ASIO driver. Only drivers with 32-bit samples work.

1. Download `pedal-desktop.exe` from the [releases](https://github.com/soockee/pedal-desktop/releases) and start it. Windows may warn about it, because it is not signed.
2. Turn your speakers or headphones down, choose your driver and click **Start**.
3. Switch effects on and turn the knobs.

All inputs of the interface are mixed and played on all its outputs. A microphone next to speakers can feed back.

If you hear crackling, choose a larger buffer. If the sound comes too late, choose a smaller one. The driver may keep that size for other programs.

Changing the delay time while playing starts the echoes over.

## Buttons and LEDs

The ESP32 board of [pedal-rs](https://github.com/soockee/pedal-rs#buttons-and-leds) can switch the effects. Connect it by USB, before or after starting the app. "Buttons connected" appears, and from then on the buttons, the LEDs and the window always show the same. When the board connects, the window takes over what is on there.

The app keeps the board's port open. Close the app before you flash the board or open its monitor.

## Build

You need Podman, and [pedal-rs](https://github.com/soockee/pedal-rs) and [record-rs](https://github.com/soockee/record-rs) next to this folder. This checks and tests everything and puts the program into `dist`:

```powershell
./build.ps1
```

Because the effects are taken from the folder next to this one, a change in `pedal-rs/effects` is in the app after the next build.

## Release

GitHub builds the exe on every push. To publish it as a release, set the version in `Cargo.toml`, then push a tag:

```powershell
git tag v0.1.0
git push origin v0.1.0
```
