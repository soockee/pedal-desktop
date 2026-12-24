// No console window next to the app.
#![windows_subsystem = "windows"]

use std::io::{self, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use pedal_desktop::{Knobs, board, button_key, button_state};
use serialport::{SerialPort, SerialPortType};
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
    /// The ESP32 with the buttons and LEDs, once it has answered.
    buttons: Mutex<Option<Box<dyn SerialPort>>>,
}

impl Pedal {
    /// Waits until the driver is closed.
    fn stop(&self) {
        if let Some(playing) = self.playing.lock().unwrap().take() {
            playing.stop.store(true, Ordering::Relaxed);
            let _ = playing.thread.join();
        }
    }

    /// Sends one key to the board. False means that there is no board.
    fn send(&self, key: u8) -> bool {
        let mut buttons = self.buttons.lock().unwrap();
        buttons
            .as_mut()
            .is_some_and(|port| port.write_all(&[key]).is_ok())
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

/// Turns an effect on the board on and off. The board answers, and the window hears about it
/// by the event "switch". False means that there is no board.
#[tauri::command(async)]
fn press(pedal: State<Pedal>, effect: &str) -> bool {
    button_key(effect).is_some_and(|key| pedal.send(key))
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
                    if app
                        .state::<Pedal>()
                        .buttons
                        .lock()
                        .unwrap()
                        .take()
                        .is_some()
                    {
                        let _ = app.emit("buttons-gone", ());
                    }
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    });
    // After a reload of the window, the board is already there.
    pedal.send(b'?');
}

/// The port of the USB chip on the ESP32 board, a CP210x.
fn board_port() -> Option<String> {
    let ports = serialport::available_ports().ok()?;
    let board = ports.into_iter().find(|port| {
        matches!(&port.port_type, SerialPortType::UsbPort(usb) if (usb.vid, usb.pid) == (0x10c4, 0xea60))
    })?;
    Some(board.port_name)
}

/// Passes the board's switches on to the window until the board is gone.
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
            } else if let Some(state) = button_state(&text) {
                let mut buttons = pedal.buttons.lock().unwrap();
                if buttons.is_none() {
                    *buttons = Some(port.try_clone()?);
                }
                let _ = app.emit("switch", state);
            }
            line.clear();
        }
    }
}

fn main() {
    tauri::Builder::default()
        .manage(Pedal::default())
        .invoke_handler(tauri::generate_handler![
            drivers,
            start,
            stop,
            turn,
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
