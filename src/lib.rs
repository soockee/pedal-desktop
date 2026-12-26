//! The pedalboard: the rig of pedal-rs with knobs that can be turned while playing, and the
//! songs, whose sections can be changed and saved.

mod recording;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::{fs, io};

use board::{SWITCHES, settings_line};
use effects::{KNOBS, Knob, Rig, Settings};
use serde::Serialize;
use songs::SONGS;

pub use recording::Recording;

/// A number that one thread can change while another reads it.
struct Shared(AtomicU32);

impl Shared {
    fn new(value: f32) -> Self {
        Self(AtomicU32::new(value.to_bits()))
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    fn set(&self, value: f32) {
        self.0.store(value.to_bits(), Ordering::Relaxed);
    }
}

/// What the window changes and the audio thread reads.
pub struct Knobs {
    /// In the order of [`Knob::all`].
    rig: Vec<Shared>,
    /// The volume of the whole app. It does not belong to a song.
    volume: Shared,
    sample_rate: Shared,
    /// While recording. The window puts it there and takes it away.
    recording: Mutex<Option<Recording>>,
}

impl Default for Knobs {
    fn default() -> Self {
        let rig = KNOBS.iter().map(|knob| Shared::new(knob.default));
        Self {
            rig: rig.collect(),
            volume: Shared::new(0.0),
            sample_rate: Shared::new(48_000.0),
            recording: Mutex::new(None),
        }
    }
}

impl Knobs {
    pub fn set(&self, name: &str, value: f32) -> Result<(), String> {
        if name == "main_volume" {
            self.volume.set(value.clamp(0.0, 1.0));
            return Ok(());
        }
        let knob = Knob::from_name(name).ok_or(format!("there is no knob {name:?}"))?;
        self.rig[knob as usize].set(value); // the settings check the range
        Ok(())
    }

    /// Call this while the board is playing.
    pub fn start_recording(&self) {
        // Made before the lock is taken, because reserving the memory takes a moment.
        let recording = Recording::new(self.sample_rate.get());
        *self.recording.lock().unwrap() = Some(recording);
    }

    pub fn stop_recording(&self) -> Option<Recording> {
        self.recording.lock().unwrap().take()
    }

    fn settings(&self) -> Settings {
        let mut settings = Settings::default();
        for &knob in Knob::all() {
            settings.set(knob, self.rig[knob as usize].get());
        }
        settings
    }
}

/// Returns the function that runs the whole board on each buffer. It never blocks
/// or allocates, so the audio driver can call it.
pub fn board(knobs: &Knobs, sample_rate: f32) -> impl FnMut(&mut [f32]) + Send {
    let mut rig = Rig::new(sample_rate);
    let mut volume = 0.0;
    knobs.sample_rate.set(sample_rate);
    move |samples| {
        // Never wait for the window: it holds the lock only while starting or stopping.
        let mut recording = knobs.recording.try_lock().ok();
        let mut recording = recording
            .as_mut()
            .and_then(|recording| recording.as_mut())
            .filter(|recording| recording.has_room(samples.len()));
        if let Some(recording) = &mut recording {
            recording.add_bass(samples);
        }
        rig.process(samples, &knobs.settings());
        if let Some(recording) = &mut recording {
            recording.add_with_effects(samples);
        }
        let goal = knobs.volume.get();
        for sample in samples {
            volume += (goal - volume) * 0.002; // glides, so that it does not crackle
            *sample *= volume;
        }
    }
}

/// Everything the window needs to draw the pedals and the songs.
#[derive(Serialize)]
pub struct Info {
    knobs: Vec<KnobInfo>,
    songs: Vec<SongInfo>,
    /// The effects that the buttons of the board switch.
    switches: Vec<&'static str>,
}

#[derive(Serialize)]
struct KnobInfo {
    name: &'static str,
    label: &'static str,
    unit: &'static str,
    min: f32,
    max: f32,
    step: f32,
}

#[derive(Serialize)]
struct SongInfo {
    name: &'static str,
    about: &'static str,
    sections: Vec<&'static str>,
}

pub fn info() -> Info {
    let knobs = KNOBS.iter().map(|knob| KnobInfo {
        name: knob.name,
        label: knob.label,
        unit: knob.unit,
        min: knob.min,
        max: knob.max,
        step: knob.step,
    });
    let songs = SONGS.iter().map(|song| SongInfo {
        name: song.name,
        about: song.about,
        sections: song.sections.iter().map(|section| section.name).collect(),
    });
    Info {
        knobs: knobs.collect(),
        songs: songs.collect(),
        switches: SWITCHES.iter().map(|(name, ..)| *name).collect(),
    }
}

/// The folder with one text file for every section that was changed.
pub struct Sounds(pub PathBuf);

impl Sounds {
    fn file(&self, song: usize, section: usize) -> Result<PathBuf, String> {
        let exists = SONGS
            .get(song)
            .is_some_and(|song| section < song.sections.len());
        if !exists {
            return Err(format!("there is no song {song} with a section {section}"));
        }
        // Does not depend on the order of the songs.
        let name = SONGS[song].name.chars().filter(char::is_ascii_alphanumeric);
        let name: String = name.collect();
        Ok(self.0.join(format!("{name}-{section}.txt")))
    }

    /// The knobs of a section, one line each, and whether they differ from the original.
    pub fn load(&self, song: usize, section: usize) -> Result<(String, bool), String> {
        match fs::read_to_string(self.file(song, section)?) {
            Ok(text) => Ok((Settings::from_text(&text).to_text(), true)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok((SONGS[song].sections[section].settings().to_text(), false))
            }
            Err(error) => Err(format!("the saved sound could not be read: {error}")),
        }
    }

    pub fn save(&self, song: usize, section: usize, text: &str) -> Result<(), String> {
        let file = self.file(song, section)?;
        replace(&file, &Settings::from_text(text).to_text())
            .map_err(|error| format!("the sound could not be saved: {error}"))
    }

    /// Brings the original back.
    pub fn reset(&self, song: usize, section: usize) -> Result<(), String> {
        match fs::remove_file(self.file(song, section)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(format!("the saved sound could not be removed: {error}"))
            }
            _ => Ok(()),
        }
    }
}

/// Writes a new file first, so that a crash never leaves half a file.
fn replace(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = file.with_extension("new");
    fs::write(&new, text)?;
    fs::rename(new, file)
}

/// The command that puts a sound on the ESP32 board.
pub fn board_command(knobs: &str) -> String {
    format!(":sound {}\n", settings_line(&Settings::from_text(knobs)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns the knobs of a section and plays a steady note through the board.
    fn play(knobs: &Knobs, seconds: f32) -> Vec<f32> {
        let mut sound: Vec<f32> = (0..(seconds * 48_000.0) as usize)
            .map(|i| 0.4 * (i as f32 * 0.0144).sin())
            .collect();
        sound.chunks_mut(64).for_each(board(knobs, 48_000.0));
        sound
    }

    fn loudest(sound: &[f32]) -> f32 {
        sound.iter().fold(0.0, |max, sample| sample.abs().max(max))
    }

    fn sounds(test: &str) -> Sounds {
        let folder = std::env::temp_dir().join(format!("pedal-desktop-{test}"));
        let _ = fs::remove_dir_all(&folder);
        Sounds(folder)
    }

    #[test]
    fn starts_silent() {
        assert_eq!(loudest(&play(&Knobs::default(), 0.1)), 0.0);
    }

    #[test]
    fn the_window_turns_the_rig() {
        let knobs = Knobs::default();
        knobs.set("main_volume", 1.0).unwrap();
        assert!(loudest(&play(&knobs, 0.5)) > 0.1);
        knobs.set("clean", 0.0).unwrap();
        knobs.set("effects", 0.0).unwrap();
        let sound = play(&knobs, 0.5);
        assert!(loudest(&sound[12_000..]) < 0.001);
    }

    #[test]
    fn the_window_shows_every_knob_once() {
        let window = include_str!("../ui/main.js");
        let mut shown: Vec<&str> = window
            .split("knobs: [")
            .skip(1)
            .flat_map(|rest| rest.split(']').next().unwrap().split(", "))
            .map(|name| name.trim_matches('"'))
            .collect();
        let mut all: Vec<&str> = KNOBS.iter().map(|knob| knob.name).collect();
        shown.sort();
        all.sort();
        assert_eq!(shown, all);
    }

    #[test]
    fn records_without_and_with_effects() {
        let knobs = Knobs::default(); // the volume is 0, but the recording is not silent
        let mut board = board(&knobs, 48_000.0);
        board(&mut [0.4; 64]);
        knobs.start_recording();
        for _ in 0..100 {
            board(&mut [0.4; 64]);
        }
        let recording = knobs.stop_recording().unwrap();
        board(&mut [0.4; 64]);
        assert!(knobs.stop_recording().is_none());

        let folder = std::env::temp_dir().join("pedal-desktop-records");
        let _ = fs::remove_dir_all(&folder);
        recording.save(&folder, "Test", "").unwrap();
        let samples = |file: &str| -> Vec<f32> {
            let wav = fs::read(folder.join(file)).unwrap();
            let (numbers, _) = wav[44..].as_chunks::<4>();
            numbers
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect()
        };
        assert_eq!(samples("Test 1 bass.wav"), [0.4; 6400]);
        let wet = samples("Test 1 with effects.wav");
        assert!(wet.len() == 6400 && loudest(&wet) > 0.1 && wet[6000] != 0.4);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn unknown_knobs_are_refused_and_wild_values_are_limited() {
        let knobs = Knobs::default();
        assert!(knobs.set("reverb", 1.0).is_err());
        knobs.set("clean", 50.0).unwrap();
        knobs.set("fuzz", f32::NAN).unwrap();
        assert_eq!(knobs.settings().get(Knob::Clean), 1.0);
        assert_eq!(knobs.settings().get(Knob::Fuzz), Knob::Fuzz.info().default);
    }

    #[test]
    fn a_section_can_be_saved_and_reset() {
        let sounds = sounds("save");
        let (original, changed) = sounds.load(1, 2).unwrap();
        assert!(!changed && original.contains("fuzz 0.25\n"));

        sounds.save(1, 2, "fuzz 0.4\nclean 0.5\n").unwrap();
        let (text, changed) = sounds.load(1, 2).unwrap();
        assert!(changed && text.contains("fuzz 0.4\n") && text.contains("clean 0.5\n"));
        assert!(!sounds.load(1, 1).unwrap().1, "another section changed too");

        // A file from before there was a compressor turns it off.
        fs::write(sounds.file(1, 2).unwrap(), "fuzz 0.4\n").unwrap();
        assert!(sounds.load(1, 2).unwrap().0.contains("compress 0\n"));

        sounds.reset(1, 2).unwrap();
        sounds.reset(1, 2).unwrap(); // nothing to do is fine
        assert_eq!(sounds.load(1, 2).unwrap(), (original, false));
        let _ = fs::remove_dir_all(&sounds.0);
    }

    #[test]
    fn sections_that_do_not_exist_are_refused() {
        let sounds = sounds("missing");
        for (song, section) in [(99, 0), (0, 1), (1, 9)] {
            assert!(sounds.load(song, section).is_err());
            assert!(sounds.save(song, section, "").is_err());
            assert!(sounds.reset(song, section).is_err());
        }
        assert!(!sounds.0.exists());
    }

    #[test]
    fn every_section_has_its_own_file() {
        let sounds = Sounds(PathBuf::new());
        let mut files = std::collections::HashSet::new();
        for (index, song) in SONGS.iter().enumerate() {
            for section in 0..song.sections.len() {
                assert!(files.insert(sounds.file(index, section).unwrap()));
            }
        }
        // Sounds that people have already saved must be found again.
        assert!(files.contains(Path::new("Pneuma-0.txt")));
    }

    #[test]
    fn the_board_gets_the_whole_sound_in_one_line() {
        let command = board_command("cutoff 300\nfuzz 0.4\n");
        assert!(command.starts_with(":sound ") && command.ends_with('\n'));
        assert!(command.contains(" cutoff 300 ") && command.contains(" fuzz 0.4 "));
        // The board reads at most 1500 letters.
        assert!(command.len() < 1000 && command.matches('\n').count() == 1);
    }
}
