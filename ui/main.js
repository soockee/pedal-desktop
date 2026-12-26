const { invoke } = window.__TAURI__.core;
const $ = id => document.getElementById(id);

// In the order in which the sound goes through them. The first knob of "on" switches the pedal:
// off means that it is sent as 0. Its value is what a pedal starts with when it was 0.
const PEDALS = [
  { title: "Compressor", color: "#d9c65a", knobs: ["compress"], on: ["compress", 0.6] },
  { title: "Tone", color: "#b9a0e6", knobs: ["cutoff", "resonance", "sweep", "sweep_rate", "touch"] },
  { title: "Tremolo", color: "#5cbf9b", knobs: ["tremolo_rate", "tremolo_depth"], on: ["tremolo_depth", 0.8], effect: "tremolo" },
  { title: "Octave", color: "#e58fc0", knobs: ["pitch_steps", "pitch_level", "pitch_dry"], on: ["pitch_level", 0.7] },
  { title: "Chorus", color: "#6cc3d5", knobs: ["chorus"], on: ["chorus", 0.5] },
  { title: "Flanger", color: "#e8746a", knobs: ["flanger_rate", "flanger_depth", "flanger_feedback"], on: ["flanger_depth", 0.7], effect: "flanger" },
  { title: "Drive", color: "#f0a035", knobs: ["fuzz", "split", "bite", "gate"], on: ["fuzz", 0.5], effect: "drive" },
  { title: "Delay", color: "#7fa8e8", knobs: ["delay_time", "delay_level", "delay_feedback"], on: ["delay_level", 0.4], effect: "delay" },
  { title: "Amps", color: "#c9ccc4", knobs: ["clean", "effects", "deep", "bass", "middle", "treble", "presence", "presence_at", "volume"] },
  { title: "Room", color: "#a8c47a", knobs: ["room"], on: ["room", 0.35] },
];

let songs = [], switches = [];
let playing = false;
let recording; // the timer that shows the length, while recording
let song = 0, section = 0;
let saved = false; // whether this section has a saved version
const knobs = new Map(); // name -> { input, shown, unit, pedal }
const unsaved = new Map(); // "song section" -> knobs that were turned but not saved

function show(message, isError = false) {
  $("message").textContent = message;
  $("message").classList.toggle("error", isError);
}
const showError = error => show(String(error), true);

function setPlaying(value) {
  playing = value;
  $("play").textContent = playing ? "Stop" : "Start";
  $("driver").disabled = $("buffer").disabled = playing;
  $("record").disabled = !playing && !recording;
}

/* The pedals */

const isOff = pedal => pedal.button?.ariaPressed === "false";

function send(name) {
  const { input, shown, unit, pedal } = knobs.get(name);
  // Do not change a number while it is being typed.
  if (shown !== document.activeElement) shown.value = input.value + (shown.tagName === "OUTPUT" ? unit : "");
  const value = isOff(pedal) && pedal.on[0] === name ? 0 : input.valueAsNumber;
  invoke("turn", { knob: name, value }).catch(showError);
}

function turned(name) {
  send(name);
  unsaved.set(`${song} ${section}`, soundAsText());
  updateButtons();
}

function setSwitch(pedal, on) {
  pedal.button.ariaPressed = String(on);
  pedal.button.textContent = on ? "On" : "Off";
  pedal.element.classList.toggle("off", !on);
  send(pedal.on[0]);
}

function press(pedal, on) {
  setSwitch(pedal, on);
  // In the first song the switches with a button on the board are not part of the sound.
  if (song > 0 || !pedal.effect) turned(pedal.on[0]);
}

function draw(pedal, infos) {
  const element = pedal.element = document.createElement("section");
  element.className = "pedal";
  element.style.background = pedal.color;
  element.innerHTML = `<header><h2>${pedal.title}</h2></header>`;
  if (pedal.on) {
    const button = pedal.button = document.createElement("button");
    button.className = "switch";
    button.ariaLabel = pedal.title;
    button.addEventListener("click", () => press(pedal, isOff(pedal)));
    element.firstChild.append(button);
  }
  for (const name of pedal.knobs) {
    const info = infos.find(info => info.name === name);
    const label = document.createElement("label");
    const input = Object.assign(document.createElement("input"), { type: "range", min: info.min, max: info.max, step: info.step });
    let shown = document.createElement("output");
    if (name === "delay_time") {
      shown = Object.assign(document.createElement("input"), { type: "number", min: info.min, max: info.max, ariaLabel: "Time in milliseconds" });
      shown.addEventListener("input", () => {
        if (!shown.value || !shown.validity.valid) return;
        input.value = shown.value;
        turned(name);
      });
      shown.addEventListener("blur", () => { shown.value = input.value; });
    }
    input.addEventListener("input", () => turned(name));
    label.append(info.label + (name === "delay_time" ? " ms" : ""), input, shown);
    element.append(label);
    knobs.set(name, { input, shown, unit: info.unit, pedal });
  }
  $("pedals").append(element);
}

/* Songs and their sections */

function soundAsText(offIsZero = song > 0) {
  const lines = [...knobs].map(([name, { input, pedal }]) => {
    // The first song keeps the knobs of pedals with a button on the board, because those always
    // start switched off. For all others, off is part of the sound.
    const off = (offIsZero || !pedal.effect) && isOff(pedal) && pedal.on[0] === name;
    return `${name} ${off ? 0 : input.value}\n`;
  });
  return lines.join("");
}

function updateButtons() {
  const changed = unsaved.has(`${song} ${section}`);
  $("save").disabled = !changed;
  $("original").disabled = !changed && !saved;
  for (const [i, button] of [...$("sections").children].entries()) {
    button.ariaPressed = String(i === section);
    button.textContent = songs[song].sections[i] + (unsaved.has(`${song} ${i}`) ? " *" : "");
  }
}

let opened = 0;
async function open(newSong, newSection) {
  const number = ++opened;
  const [text, isSaved] = await invoke("load", { song: newSong, section: newSection });
  if (number !== opened) return; // another section was chosen in the meantime
  const songChanged = newSong !== song || !$("sections").children.length;
  [song, section, saved] = [newSong, newSection, isSaved];

  if (songChanged) {
    $("song").selectedIndex = song;
    $("about").textContent = songs[song].about;
    $("sections").replaceChildren(...songs[song].sections.map((_, i) => {
      const button = document.createElement("button");
      button.addEventListener("click", () => open(song, i).catch(showError));
      return button;
    }));
  }
  const values = new Map((unsaved.get(`${song} ${section}`) ?? text).trim().split("\n").map(line => line.split(" ")));
  for (const pedal of PEDALS) {
    if (!pedal.on) continue;
    const [name, start] = pedal.on;
    const on = Number(values.get(name)) > 0;
    // Switching the pedal on later should be heard.
    if (!on) values.set(name, start);
    // For free playing, the pedals with a button on the board start switched off.
    setSwitch(pedal, on && (song > 0 || !pedal.effect));
  }
  for (const [name, value] of values) {
    if (!knobs.has(name)) continue;
    knobs.get(name).input.value = value;
    send(name);
  }
  updateButtons();
}

$("song").addEventListener("change", () => open($("song").selectedIndex, 0).catch(showError));

$("save").addEventListener("click", async () => {
  try {
    await invoke("save", { song, section, knobs: soundAsText() });
    unsaved.delete(`${song} ${section}`);
    saved = true;
    updateButtons();
    show(`Saved ${songs[song].name}, ${songs[song].sections[section]}`);
  } catch (error) { showError(error); }
});

$("original").addEventListener("click", async () => {
  if (!confirm(`Bring back the original sound of ${songs[song].name}, ${songs[song].sections[section]}? Your version is deleted.`)) return;
  try {
    await invoke("reset", { song, section });
    unsaved.delete(`${song} ${section}`);
    await open(song, section);
  } catch (error) { showError(error); }
});

/* Playing */

$("volume").addEventListener("input", sendVolume);
function sendVolume() {
  $("volume-shown").value = $("volume").value;
  invoke("turn", { knob: "main_volume", value: $("volume").valueAsNumber }).catch(showError);
}

$("play").addEventListener("click", async () => {
  if (playing) return invoke("stop");
  setPlaying(true);
  show("Playing");
  await invoke("start", { driver: $("driver").value, buffer: Number($("buffer").value) || null });
});

/* Recording the bass without and with the effects */

const LONGEST = 120; // seconds, as in recording.rs

$("record").addEventListener("click", () => (recording ? stopRecording() : startRecording()).catch(showError));

async function startRecording() {
  await invoke("start_recording");
  const start = Date.now();
  const tick = () => {
    const seconds = Math.floor((Date.now() - start) / 1000);
    $("record").textContent = `Stop recording ${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
    if (seconds >= LONGEST) stopRecording().catch(showError);
  };
  recording = setInterval(tick, 250);
  $("record").ariaPressed = "true";
  tick();
}

async function stopRecording() {
  if (!recording) return;
  clearInterval(recording);
  recording = undefined;
  $("record").ariaPressed = "false";
  $("record").textContent = "Record";
  $("record").disabled = !playing;
  const title = `${songs[song].name} ${songs[song].sections[section]}`;
  show(`Saved ${await invoke("stop_recording", { title, knobs: soundAsText(true) })}`);
}

/* The board: it keeps one sound, and its buttons also switch the pedals here */

$("board").addEventListener("click", () => invoke("put_on_board", { knobs: soundAsText(true) }).catch(showError));

let boardOn; // which effects are on there, while it is connected
function followBoard({ payload: on }) {
  $("board").hidden = false;
  const before = boardOn ?? on;
  boardOn = on;
  for (const pedal of PEDALS) {
    const i = switches.indexOf(pedal.effect);
    // Only what a button has just changed, because the board may have another sound.
    if (i >= 0 && on[i] !== before[i] && on[i] === isOff(pedal)) press(pedal, on[i]);
  }
}

async function setup() {
  const info = await invoke("get_info");
  ({ songs, switches } = info);
  PEDALS.forEach(pedal => draw(pedal, info.knobs));
  for (const song of songs) $("song").add(new Option(song.name));
  await open(0, 0);
  sendVolume();

  const { listen } = window.__TAURI__.event;
  await listen("stopped", ({ payload: error }) => {
    setPlaying(false);
    show(error ?? "Stopped", Boolean(error));
    stopRecording().catch(showError); // what was played until now is kept
  });
  await listen("board", followBoard);
  await listen("board-gone", () => {
    $("board").hidden = true;
    boardOn = undefined;
  });
  await listen("board-stored", ({ payload: error }) => show(error ? `The board says: ${error}` : "The sound is on the board. It keeps it without the computer.", Boolean(error)));
  await invoke("find_buttons");
  const drivers = await invoke("drivers");
  for (const name of drivers) $("driver").add(new Option(name));
  $("play").disabled = drivers.length === 0;
  show(drivers.length ? "Start with the volume low. A microphone next to speakers can feed back." : "No ASIO driver found. Connect your audio interface and restart the app.", !drivers.length);
}
setup().catch(showError);
