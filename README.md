# pedal-desktop

A bass pedalboard for Windows: choose a song by Tool and a section of it, and turn the knobs of ten pedals while playing.

It is written in Rust with [Tauri](https://tauri.app). The effects come from [pedal-rs](https://github.com/soockee/pedal-rs), where they also run on an ESP32, and the sound goes through [record-rs](https://github.com/soockee/record-rs).

## Use

You need 64-bit Windows and an audio interface with an ASIO driver. Only drivers with 32-bit samples work.

1. Download `pedal-desktop.exe` from the [releases](https://github.com/soockee/pedal-desktop/releases) and start it. Windows may warn about it, because it is not signed.
2. Turn your speakers or headphones down, choose your driver and click **Start**.
3. Choose a song and a section, or stay in "Own sound" to try the pedals.
4. Turn the knobs until it sounds right, then click **Save**. A `*` marks sections with changes that are not saved.

Interviews and gear lists tell which effects Justin Chancellor uses in which song, but almost never how the knobs stand. The line below the song says what is known. Everything else is a starting point.

Your versions are text files in `%APPDATA%\io.github.soockee.pedal-desktop\sounds`. **Back to original** deletes the version of the chosen section.

All inputs of the interface are mixed and played on all its outputs. A microphone next to speakers can feed back.

If you hear crackling, choose a larger buffer. If the sound comes too late, choose a smaller one. The driver may keep that size for other programs.

The octave works with one note at a time. Chords sound rough. It is tuned for 48,000 samples per second: at 96,000, notes below about 70 Hz get rough too.

## Record

While playing, click **Record**, and again to stop, after at most two minutes. Your music folder then has a folder `Pedal` with three files for each recording: the plain bass, the bass with effects, and the knobs. The main volume does not change a recording.

## Buttons and LEDs

The ESP32 board of [pedal-rs](https://github.com/soockee/pedal-rs#buttons-and-leds) keeps one sound and plays it without the computer. Connect it by USB, before or after starting the app. Then:

- **Put this sound on the board** sends what you hear in the window, also knobs you have not saved. The board remembers it when the power is off. Nothing else in the window changes the board.
- The four buttons on the board also switch the same pedals in the window.

The board needs the program of pedal-rs from the same version or later. An older one is ignored, or leaves out the knobs that it does not know.

The app keeps the board's port open. Close the app before you flash the board or open its monitor.

## Build

You need Podman, and [pedal-rs](https://github.com/soockee/pedal-rs) and [record-rs](https://github.com/soockee/record-rs) next to this folder. This checks and tests everything and puts the program into `dist`:

```powershell
./build.ps1
```

Because the effects are taken from the folder next to this one, a change in `pedal-rs/effects` is in the app after the next build.

## Release

GitHub tests, builds and releases a new version (`v0.5.` and a number) on every push to `main`, unless only `.md` files changed. It uses the newest `main` of pedal-rs and record-rs, so push those first. After a change only there, start it by hand: Actions, Release, "Run workflow".
