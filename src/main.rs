// No console window next to the app.
#![windows_subsystem = "windows"]

use std::io::{self, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use effects::Board;
use pedal_desktop::{Info, Knobs, Sounds, board, button_key, info};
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
    esp32: Mutex<Option<Esp32>>,
}

struct Esp32 {
    port: Box<dyn SerialPort>,
    /// Sections it still has to store. It gets the next one when it has answered.
    to_store: Vec<String>,
    /// Whether it is just storing one.
    storing: bool,
}

impl Esp32 {
    fn store(&mut self, command: String) {
        self.to_store.push(command);
        if !self.storing {
            self.store_next();
        }
    }

    /// An error means that the board is gone. The listening thread notices that too.
    fn store_next(&mut self) {
        self.storing = !self.to_store.is_empty();
        if self.storing {
            let command = self.to_store.remove(0);
            let _ = self.port.write_all(command.as_bytes());
        }
    }
}

impl Pedal {
    /// Waits until the driver is closed.
    fn stop(&self) {
        if let Some(playing) = self.playing.lock().unwrap().take() {
            playing.stop.store(true, Ordering::Relaxed);
            let _ = playing.thread.join();
        }
    }

    fn esp32(&self) -> MutexGuard<'_, Option<Esp32>> {
        self.esp32.lock().unwrap()
    }

    /// Sends keys to the board. False means that there is no board.
    fn send(&self, keys: &[u8]) -> bool {
        let mut esp32 = self.esp32();
        esp32
            .as_mut()
            .is_some_and(|esp32| esp32.port.write_all(keys).is_ok())
    }

    /// Gives the board the version of a section that is saved here.
    fn store_on_board(&self, song: usize, section: usize) -> Result<(), String> {
        let command = self.sounds.board_command(song, section)?;
        if let Some(esp32) = self.esp32().as_mut() {
            esp32.store(command);
        }
        Ok(())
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
    pedal.sounds.save(song, section, knobs)?;
    pedal.store_on_board(song, section)
}

#[tauri::command(async)]
fn reset(pedal: State<Pedal>, song: usize, section: usize) -> Result<(), String> {
    pedal.sounds.reset(song, section)?;
    pedal.store_on_board(song, section)
}

/// Tells the board which section was chosen in the window.
#[tauri::command(async)]
fn choose(pedal: State<Pedal>, song: usize, section: usize) {
    pedal.send(format!(":song {song} {section}\n").as_bytes());
}

/// Turns an effect on the board on and off. The board answers, and the window hears about it
/// by the event "board". False means that there is no board.
#[tauri::command(async)]
fn press(pedal: State<Pedal>, effect: &str) -> bool {
    button_key(effect).is_some_and(|key| pedal.send(&[key]))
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
                    if app.state::<Pedal>().esp32().take().is_some() {
                        let _ = app.emit("board-gone", ());
                    }
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    });
    // After a reload of the window, the board is already there.
    pedal.send(b"?");
}

/// The port of the USB chip on the ESP32 board, a CP210x.
fn board_port() -> Option<String> {
    let ports = serialport::available_ports().ok()?;
    let board = ports.into_iter().find(|port| {
        matches!(&port.port_type, SerialPortType::UsbPort(usb) if (usb.vid, usb.pid) == (0x10c4, 0xea60))
    })?;
    Some(board.port_name)
}

/// Tells the window what is chosen on the board, until the board is gone.
fn listen(app: &AppHandle, port_name: &str) -> io::Result<()> {
    let mut port = serialport::new(port_name, 115_200)
        .timeout(Duration::from_millis(100))
        .open()?;
    port.write_all(b"?")?;

    let pedal = app.state::<Pedal>();
    let mut state = Board::default();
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
            } else if text.starts_with("stored") || text.starts_with("not stored") {
                if let Some(esp32) = pedal.esp32().as_mut() {
                    esp32.store_next();
                }
                if text.starts_with("not") {
                    let _ = app.emit("board-error", text.trim());
                }
            } else if state.listen(&text) {
                let mut esp32 = pedal.esp32();
                if esp32.is_none() {
                    // An older program on the board does not know songs and commands.
                    if !text.starts_with("song") {
                        line.clear();
                        continue;
                    }
                    let mut new = Esp32 {
                        port: port.try_clone()?,
                        to_store: pedal.sounds.all_board_commands(),
                        storing: false,
                    };
                    new.store_next();
                    *esp32 = Some(new);
                }
                let _ = app.emit("board", (state.song, state.section, state.on));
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
            choose,
            press,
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
