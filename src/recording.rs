//! Records the bass without and with the effects, and saves both as WAV files.

use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// The longest recording. All memory is reserved at the start, because the audio thread must
/// not ask for more.
const SECONDS: usize = 120;

pub struct Recording {
    sample_rate: f32,
    bass: Vec<f32>,
    with_effects: Vec<f32>,
}

impl Recording {
    pub fn new(sample_rate: f32) -> Self {
        let length = SECONDS * sample_rate as usize;
        Self {
            sample_rate,
            bass: Vec::with_capacity(length),
            with_effects: Vec::with_capacity(length),
        }
    }

    /// Whether `length` more samples fit. After that, the recording is full.
    pub fn has_room(&self, length: usize) -> bool {
        self.bass.len() + length <= self.bass.capacity()
    }

    pub fn add_bass(&mut self, samples: &[f32]) {
        self.bass.extend_from_slice(samples);
    }

    pub fn add_with_effects(&mut self, samples: &[f32]) {
        self.with_effects.extend_from_slice(samples);
    }

    /// Saves "Schism 1 bass.wav", "Schism 1 with effects.wav" and "Schism 1 knobs.txt" with the
    /// next free number. Returns the name without the last part.
    pub fn save(&self, folder: &Path, title: &str, knobs: &str) -> Result<String, String> {
        if self.bass.is_empty() {
            return Err("Nothing was recorded".into());
        }
        // The title is only made of names of songs, but never let it leave the folder.
        let title: String = title
            .chars()
            .filter(|letter| letter.is_alphanumeric() || " &+()-".contains(*letter))
            .collect();
        let path = |name: &str, part: &str| -> PathBuf { folder.join(format!("{name} {part}")) };
        let name = (1..)
            .map(|number| format!("{title} {number}"))
            .find(|name| !path(name, "bass.wav").exists())
            .expect("there is always a next number");
        fs::create_dir_all(folder)
            .and_then(|()| self.write(&path(&name, "bass.wav"), &self.bass))
            .and_then(|()| self.write(&path(&name, "with effects.wav"), &self.with_effects))
            .and_then(|()| fs::write(path(&name, "knobs.txt"), knobs))
            .map_err(|error| format!("The recording could not be saved: {error}"))?;
        Ok(name)
    }

    /// A WAV file with one channel of 32-bit decimal numbers.
    fn write(&self, file: &Path, samples: &[f32]) -> io::Result<()> {
        let (rate, bytes) = (self.sample_rate as u32, samples.len() as u32 * 4);
        let mut wav = BufWriter::new(fs::File::create_new(file)?);
        wav.write_all(b"RIFF")?;
        wav.write_all(&(36 + bytes).to_le_bytes())?;
        wav.write_all(b"WAVEfmt ")?;
        wav.write_all(&16u32.to_le_bytes())?;
        wav.write_all(&3u16.to_le_bytes())?; // decimal numbers
        wav.write_all(&1u16.to_le_bytes())?; // one channel
        wav.write_all(&rate.to_le_bytes())?;
        wav.write_all(&(rate * 4).to_le_bytes())?;
        wav.write_all(&4u16.to_le_bytes())?;
        wav.write_all(&32u16.to_le_bytes())?;
        wav.write_all(b"data")?;
        wav.write_all(&bytes.to_le_bytes())?;
        for sample in samples {
            wav.write_all(&sample.to_le_bytes())?;
        }
        wav.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_both_sounds_and_never_overwrites() {
        let folder = std::env::temp_dir().join("pedal-desktop-recording");
        let _ = fs::remove_dir_all(&folder);
        let mut recording = Recording::new(44_100.0);
        assert!(recording.save(&folder, "Empty", "").is_err());
        recording.add_bass(&[0.5, -0.25]);
        recording.add_with_effects(&[1.0, 0.0]);

        let save = || recording.save(&folder, "Forty Six & 2, ../Intro", "fuzz 1\n");
        assert_eq!(save().unwrap(), "Forty Six & 2 Intro 1");
        assert_eq!(save().unwrap(), "Forty Six & 2 Intro 2");

        let wav = fs::read(folder.join("Forty Six & 2 Intro 1 bass.wav")).unwrap();
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(&wav[4..8], &44u32.to_le_bytes()); // all bytes after this number
        assert_eq!(&wav[24..28], &44_100u32.to_le_bytes());
        assert_eq!(
            &wav[44..],
            [0.5f32.to_le_bytes(), (-0.25f32).to_le_bytes()].concat()
        );
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 6);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn stops_when_it_is_full() {
        let mut recording = Recording::new(100.0);
        assert!(recording.has_room(12_000));
        recording.add_bass(&[0.0; 11_990]);
        assert!(recording.has_room(10) && !recording.has_room(64));
    }
}
