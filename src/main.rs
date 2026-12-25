// No console window next to the app.
#![windows_subsystem = "windows"]

use std::io::{self, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use board::read_report;
use pedal_desktop::{Info, Knobs, Sounds, board, board_command, info};
use serialport::{SerialPort, SerialPortType};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

/// The audio thread and the switch that ends it.
struct Playing {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

struct Pedal {
    knobs: Arc<Knobs>,
    playing: Mutex<Option<Playing>>,
    sounds: Sounds,
    /// The ESP32 with the buttons and LEDs, once it has answered.
    esp32: Mutex<Option<Box<dyn SerialPort>>>,
}

impl Pedal {
    /// Waits until the driver is closed.
    fn stop(&self) {
        if let Some(playing) = self.playing.lock().unwrap().take() {
            playing.stop.store(true, Ordering::Relaxed);
            let _ = playing.thread.join();
        }
    }

    /// False means that there is no board.
    fn send(&self, bytes: &[u8]) -> bool {
        let mut esp32 = self.esp32.lock().unwrap();
        esp32
            .as_mut()
            .is_some_and(|port| port.write_all(bytes).is_ok())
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

#[tauri::command(async)]
fn start_recording(pedal: State<Pedal>) {
    pedal.knobs.start_recording();
}

/// Saves the recording in the music folder and returns where.
#[tauri::command(async)]
fn stop_recording(
    app: AppHandle,
    pedal: State<Pedal>,
    title: &str,
    knobs: &str,
) -> Result<String, String> {
    let recording = pedal.knobs.stop_recording().ok_or("Nothing was recorded")?;
    let music = app.path().audio_dir().map_err(|error| error.to_string())?;
    let folder = music.join("Pedal");
    let name = recording.save(&folder, title, knobs)?;
    Ok(folder.join(name).display().to_string())
}

#[tauri::command]
fn turn(pedal: State<Pedal>, knob: &str, value: f32) -> Result<(), String> {
    pedal.knobs.set(knob, value)
}

/// The knobs and songs, for drawing the window.
#[tauri::command]
fn get_info() -> Info {
    info()
}

/// The knobs of a section, and whether it was changed and saved.
#[tauri::command]
fn load(pedal: State<Pedal>, song: usize, section: usize) -> Result<(String, bool), String> {
    pedal.sounds.load(song, section)
}

#[tauri::command(async)]
fn save(pedal: State<Pedal>, song: usize, section: usize, knobs: &str) -> Result<(), String> {
    pedal.sounds.save(song, section, knobs)
}

#[tauri::command(async)]
fn reset(pedal: State<Pedal>, song: usize, section: usize) -> Result<(), String> {
    pedal.sounds.reset(song, section)
}

/// The board answers, and the window hears about it by the event "board-stored".
#[tauri::command(async)]
fn put_on_board(pedal: State<Pedal>, knobs: &str) -> Result<(), String> {
    let sent = pedal.send(board_command(knobs).as_bytes());
    sent.then_some(())
        .ok_or_else(|| "The board is not connected".into())
}

/// The window calls this when it is ready to hear about the buttons.
#[tauri::command(async)]
fn find_buttons(app: AppHandle, pedal: State<Pedal>) {
    static START: Once = Once::new();
    START.call_once(|| {
        thread::spawn(move || {
            loop {
                if let Some(name) = board_port() {
                    // An error only means that the board is gone or its port is in use.
                    let _ = listen(&app, &name);
                    if app.state::<Pedal>().esp32.lock().unwrap().take().is_some() {
                        let _ = app.emit("board-gone", ());
                    }
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    });
    // After a reload of the window, the board is already there.
    let _ = pedal.send(b"?");
}

/// The port of the USB chip on the ESP32 board, a CP210x.
fn board_port() -> Option<String> {
    let ports = serialport::available_ports().ok()?;
    let board = ports.into_iter().find(|port| {
        matches!(&port.port_type, SerialPortType::UsbPort(usb) if (usb.vid, usb.pid) == (0x10c4, 0xea60))
    })?;
    Some(board.port_name)
}

/// Tells the window which effects are on on the board, until the board is gone.
fn listen(app: &AppHandle, port_name: &str) -> io::Result<()> {
    let mut port = serialport::new(port_name, 115_200)
        .timeout(Duration::from_millis(100))
        .open()?;
    port.write_all(b"?")?;

    let pedal = app.state::<Pedal>();
    let mut line = Vec::new();
    let mut heard = Instant::now();
    let mut bytes = [0; 256];
    loop {
        let count = match port.read(&mut bytes) {
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::TimedOut => 0,
            Err(error) => return Err(error),
        };
        if count > 0 {
            heard = Instant::now();
        } else if heard.elapsed() > Duration::from_secs(5) {
            // The board writes something every second.
            return Err(ErrorKind::TimedOut.into());
        }
        for &byte in &bytes[..count] {
            if byte != b'\n' {
                line.push(byte);
                continue;
            }
            let text = String::from_utf8_lossy(&line);
            if text.starts_with("Ready") {
                port.write_all(b"?")?; // the board has just started
            } else if text.starts_with("stored") {
                let _ = app.emit("board-stored", None::<&str>);
            } else if text.starts_with("not stored") {
                let _ = app.emit("board-stored", text.trim());
            } else if let Some(on) = read_report(&text) {
                // Only now, because an older program on the board does not know this line.
                let mut esp32 = pedal.esp32.lock().unwrap();
                if esp32.is_none() {
                    *esp32 = Some(port.try_clone()?);
                }
                let _ = app.emit("board", on);
            }
            line.clear();
        }
    }
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(Pedal {
                knobs: Arc::default(),
                playing: Mutex::default(),
                sounds: Sounds(app.path().app_data_dir()?.join("sounds")),
                esp32: Mutex::default(),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            drivers,
            start,
            stop,
            start_recording,
            stop_recording,
            turn,
            get_info,
            load,
            save,
            reset,
            put_on_board,
            find_buttons
        ])
        .build(tauri::generate_context!())
        .expect("the window could not be created")
        .run(|app, event| {
            // Close the driver properly. Otherwise the device can stay blocked.
            if let RunEvent::Exit = event {
                app.state::<Pedal>().stop();
            }
        });
}
