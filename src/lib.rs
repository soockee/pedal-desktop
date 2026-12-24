//! The pedalboard: the effects of pedal-rs in a row, with knobs that can be turned while playing.

use std::mem;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use effects::{Delay, Flanger, Tremolo, drive};

/// The effects assume this many samples per second.
const EFFECTS_RATE: f32 = 48_000.0;

/// A number that one thread can change while another reads it.
struct Knob(AtomicU32);

impl Knob {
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

/// What the window changes and the audio thread reads. An effect is off when its
/// `drive`, `depth`, `feedback` or `flanger_depth` is 0.
pub struct Knobs {
    drive: Knob,
    rate: Knob,
    depth: Knob,
    /// Milliseconds between two echoes.
    time: Knob,
    feedback: Knob,
    flanger_rate: Knob,
    flanger_depth: Knob,
    volume: Knob,

    sample_rate: Knob,
    /// Another delay time needs another buffer. It is made here, because the audio
    /// thread must not allocate memory. That thread only swaps the two.
    next_delay: Mutex<Delay>,
    delay_changed: AtomicBool,
}

impl Default for Knobs {
    fn default() -> Self {
        Self {
            drive: Knob::new(0.0),
            rate: Knob::new(4.0),
            depth: Knob::new(0.0),
            time: Knob::new(440.0),
            feedback: Knob::new(0.0),
            flanger_rate: Knob::new(0.25),
            flanger_depth: Knob::new(0.0),
            volume: Knob::new(0.0),
            sample_rate: Knob::new(EFFECTS_RATE),
            next_delay: Mutex::new(Delay::new(440.0)),
            delay_changed: AtomicBool::new(false),
        }
    }
}

impl Knobs {
    pub fn set(&self, name: &str, value: f32) -> Result<(), String> {
        match name {
            "drive" => self.drive.set(value.clamp(0.0, 1.0)),
            "rate" => self.rate.set(value.clamp(0.1, 20.0)),
            "depth" => self.depth.set(value.clamp(0.0, 1.0)),
            "feedback" => self.feedback.set(value.clamp(0.0, 0.95)),
            "flanger_rate" => self.flanger_rate.set(value.clamp(0.01, 10.0)),
            "flanger_depth" => self.flanger_depth.set(value.clamp(0.0, 1.0)),
            "volume" => self.volume.set(value.clamp(0.0, 1.0)),
            "time" => {
                self.time.set(value.clamp(1.0, 2000.0));
                self.prepare_delay();
            }
            _ => return Err(format!("there is no knob {name:?}")),
        }
        Ok(())
    }

    fn prepare_delay(&self) {
        let delay = Delay::new(self.time.get() * self.sample_rate.get() / EFFECTS_RATE);
        let mut next = self.next_delay.lock().unwrap();
        *next = delay;
        self.delay_changed.store(true, Ordering::Relaxed);
    }
}

/// Returns the function that runs the whole board on each buffer. It never blocks
/// or allocates, so the audio driver can call it.
pub fn board(knobs: &Knobs, sample_rate: f32) -> impl FnMut(&mut [f32]) + Send {
    let new_tremolo = move |rate: f32| Tremolo::new(rate * EFFECTS_RATE / sample_rate);

    knobs.sample_rate.set(sample_rate);
    knobs.prepare_delay();
    let mut delay = Delay::new(1.0); // replaced in the first buffer
    let mut rate = knobs.rate.get();
    let mut tremolo = new_tremolo(rate);
    // shortcut: at 96 kHz the flanger's delay is half as long, give Flanger the sample
    // rate when someone plays at more than 48 kHz.
    let mut flanger = Flanger::new(0.0); // gets its rate in the first buffer

    move |samples| {
        // While the window is just putting a new delay there, try again next time.
        if knobs.delay_changed.load(Ordering::Relaxed)
            && let Ok(mut next) = knobs.next_delay.try_lock()
        {
            mem::swap(&mut delay, &mut *next);
            knobs.delay_changed.store(false, Ordering::Relaxed);
        }
        // shortcut: turning the rate starts the tremolo over, give Tremolo a way to
        // change its rate when that is audible.
        if rate != knobs.rate.get() {
            rate = knobs.rate.get();
            tremolo = new_tremolo(rate);
        }
        flanger.set_rate(knobs.flanger_rate.get() * EFFECTS_RATE / sample_rate);
        let (amount, tremolo_depth) = (knobs.drive.get(), knobs.depth.get());
        let (feedback, flanger_depth) = (knobs.feedback.get(), knobs.flanger_depth.get());
        let volume = knobs.volume.get();

        for sample in samples {
            let driven = drive(*sample, amount);
            let wobbling = tremolo.process(driven, tremolo_depth);
            let echoing = delay.process(wobbling, feedback);
            *sample = flanger.process(echoing, flanger_depth) * volume;
        }
    }
}

/// The effects in the order of the buttons on the ESP32 board of pedal-rs.
const BUTTONS: [&str; 4] = ["drive", "tremolo", "delay", "flanger"];

/// The key that turns an effect on the board on and off.
pub fn button_key(effect: &str) -> Option<u8> {
    let position = BUTTONS.iter().position(|&name| name == effect)?;
    Some(b'1' + position as u8)
}

/// Reads a line like "drive on" from the board. Other lines are not about a button.
pub fn button_state(line: &str) -> Option<(&str, bool)> {
    let (effect, state) = line.trim().split_once(' ')?;
    button_key(effect)?;
    match state {
        "on" => Some((effect, true)),
        "off" => Some((effect, false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_lines_are_told_apart_from_other_lines() {
        assert_eq!(button_state("drive on\r"), Some(("drive", true)));
        assert_eq!(button_state("flanger off"), Some(("flanger", false)));
        for other in ["", "input peak -0 dB", "drive", "drive maybe", "mode on"] {
            assert_eq!(button_state(other), None, "{other}");
        }
        assert_eq!(button_key("delay"), Some(b'3'));
        assert_eq!(button_key("volume"), None);
    }

    fn knobs(values: &[(&str, f32)]) -> Knobs {
        let knobs = Knobs::default();
        knobs.set("volume", 1.0).unwrap();
        for (name, value) in values {
            knobs.set(name, *value).unwrap();
        }
        knobs
    }

    /// Plays `length` samples in buffers of 64: a click of 0.5 first if wanted, then silence.
    fn play(board: &mut impl FnMut(&mut [f32]), click: bool, length: usize) -> Vec<f32> {
        let mut sound = vec![0.0; length];
        if click {
            sound[0] = 0.5;
        }
        sound.chunks_mut(64).for_each(board);
        sound
    }

    fn loud(sound: &[f32]) -> Vec<usize> {
        (0..sound.len())
            .filter(|i| sound[*i].abs() > 0.01)
            .collect()
    }

    #[test]
    fn all_effects_off_changes_nothing() {
        let knobs = knobs(&[]);
        let mut sound = [0.5, -0.25, 0.0, 1.0];
        board(&knobs, 48_000.0)(&mut sound);
        assert_eq!(sound, [0.5, -0.25, 0.0, 1.0]);
    }

    #[test]
    fn starts_silent() {
        let knobs = Knobs::default();
        let mut sound = [0.5; 64];
        board(&knobs, 48_000.0)(&mut sound);
        assert_eq!(sound, [0.0; 64]);
    }

    #[test]
    fn every_effect_is_heard() {
        for (name, value) in [
            ("drive", 1.0),
            ("depth", 1.0),
            ("flanger_depth", 1.0),
            ("volume", 0.5),
        ] {
            let knobs = knobs(&[(name, value)]);
            let mut sound = vec![0.4; 6400];
            board(&knobs, 48_000.0)(&mut sound);
            assert!((sound[6000] - 0.4).abs() > 0.05, "{name} changes nothing");
        }
    }

    #[test]
    fn turning_the_flanger_rate_does_not_click() {
        let knobs = knobs(&[("flanger_depth", 0.5)]);
        let mut board = board(&knobs, 48_000.0);
        board(&mut [0.4; 6400]);
        knobs.set("flanger_rate", 2.0).unwrap();
        let mut sound = [0.4; 64];
        board(&mut sound);
        // The copy is still there: 0.4 plus half of 0.4.
        assert!(sound.iter().all(|sample| (sample - 0.6).abs() < 0.001));
    }

    #[test]
    fn echo_time_does_not_depend_on_the_sample_rate() {
        for (rate, expected) in [(48_000.0, 4800), (44_100.0, 4410), (96_000.0, 9600)] {
            let knobs = knobs(&[("time", 100.0), ("feedback", 0.5)]);
            let sound = play(&mut board(&knobs, rate), true, expected + 100);
            assert_eq!(loud(&sound), [0, expected]);
        }
    }

    #[test]
    fn the_time_is_in_milliseconds() {
        let knobs = knobs(&[("time", 440.0), ("feedback", 0.5)]);
        let sound = play(&mut board(&knobs, 48_000.0), true, 48_000);
        assert_eq!(loud(&sound), [0, 21_120, 42_240]);
    }

    #[test]
    fn turning_the_feedback_keeps_the_echoes() {
        let knobs = knobs(&[("time", 100.0), ("feedback", 0.5)]);
        let mut board = board(&knobs, 48_000.0);
        play(&mut board, true, 640);
        knobs.set("feedback", 0.9).unwrap();
        assert_eq!(loud(&play(&mut board, false, 4800)), [4800 - 640]);
    }

    #[test]
    fn the_echo_time_can_change_while_playing() {
        let knobs = knobs(&[("time", 100.0), ("feedback", 0.5)]);
        let mut board = board(&knobs, 48_000.0);
        play(&mut board, false, 640);
        knobs.set("time", 200.0).unwrap();
        assert_eq!(loud(&play(&mut board, true, 9700)), [0, 9600]);
    }

    #[test]
    fn a_switched_off_delay_forgets_its_echoes() {
        let knobs = knobs(&[("time", 100.0), ("feedback", 0.9)]);
        let mut board = board(&knobs, 48_000.0);
        play(&mut board, true, 640);
        knobs.set("feedback", 0.0).unwrap();
        play(&mut board, false, 4800);
        knobs.set("feedback", 0.9).unwrap();
        assert_eq!(loud(&play(&mut board, false, 9600)), []);
    }

    #[test]
    fn unknown_knobs_are_refused() {
        assert!(Knobs::default().set("reverb", 1.0).is_err());
    }
}
