// No console window next to the app.
#![windows_subsystem = "windows"]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use pedal_desktop::{Knobs, board};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

/// The audio thread and the switch that ends it.
struct Playing {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

#[derive(Default)]
struct Pedal {
    knobs: Arc<Knobs>,
    playing: Mutex<Option<Playing>>,
}

impl Pedal {
    /// Waits until the driver is closed.
    fn stop(&self) {
        if let Some(playing) = self.playing.lock().unwrap().take() {
            playing.stop.store(true, Ordering::Relaxed);
            let _ = playing.thread.join();
        }
    }
}

// The commands that wait for a driver are async, so that they do not freeze the window.

#[tauri::command(async)]
fn drivers() -> Result<Vec<String>, String> {
    // Drivers want a thread of their own, because each thread sets up Windows COM only once.
    thread::spawn(record_rs::asio_drivers)
        .join()
        .map_err(|_| "looking for drivers crashed".to_string())?
        .map_err(|error| error.to_string())
}

/// Starts playing. The window hears about the end, and about errors, by the event "stopped".
#[tauri::command(async)]
fn start(app: AppHandle, pedal: State<Pedal>, driver: String, buffer: Option<u32>) {
    pedal.stop();
    let stop = Arc::new(AtomicBool::new(false));
    let (thread_stop, knobs) = (stop.clone(), pedal.knobs.clone());
    let thread = thread::spawn(move || {
        let make_effect = |sample_rate| board(&knobs, sample_rate);
        let result = record_rs::process_asio(&driver, buffer, make_effect, None, &thread_stop);
        let _ = app.emit("stopped", result.err().map(|error| error.to_string()));
    });
    *pedal.playing.lock().unwrap() = Some(Playing { stop, thread });
}

#[tauri::command(async)]
fn stop(pedal: State<Pedal>) {
    pedal.stop();
}

#[tauri::command]
fn turn(pedal: State<Pedal>, knob: &str, value: f32) -> Result<(), String> {
    pedal.knobs.set(knob, value)
}

fn main() {
    tauri::Builder::default()
        .manage(Pedal::default())
        .invoke_handler(tauri::generate_handler![drivers, start, stop, turn])
        .build(tauri::generate_context!())
        .expect("the window could not be created")
        .run(|app, event| {
            // Close the driver properly. Otherwise the device can stay blocked.
            if let RunEvent::Exit = event {
                app.state::<Pedal>().stop();
            }
        });
}
