const { invoke } = window.__TAURI__.core;
const $ = id => document.getElementById(id);
let playing = false;

function show(message, isError = false) {
  $("message").textContent = message;
  $("message").classList.toggle("error", isError);
}

function setPlaying(value) {
  playing = value;
  $("play").textContent = playing ? "Stop" : "Start";
  $("driver").disabled = $("buffer").disabled = playing;
}

// Switching an effect off means turning its data-switch knob to 0.
function send(knob) {
  const off = "switch" in knob.dataset && knob.closest(".pedal").querySelector(".switch").ariaPressed === "false";
  const shown = knob.parentElement.querySelector("output, input[type=number]");
  // Do not change a number while it is being typed.
  if (shown !== document.activeElement) shown.value = knob.value + (knob.dataset.unit ?? "");
  invoke("turn", { knob: knob.dataset.knob, value: off ? 0 : knob.valueAsNumber }).catch(error => show(error, true));
}

for (const knob of document.querySelectorAll("[data-knob]")) {
  knob.addEventListener("input", () => send(knob));
  send(knob);
}

for (const number of document.querySelectorAll("input[type=number]")) {
  const knob = number.parentElement.querySelector("[data-knob]");
  number.addEventListener("input", () => {
    if (!number.value || !number.validity.valid) return;
    knob.value = number.value;
    send(knob);
  });
  number.addEventListener("blur", () => { number.value = knob.value; });
}

function setSwitch(button, on) {
  button.ariaPressed = String(on);
  button.textContent = on ? "On" : "Off";
  send(button.closest(".pedal").querySelector("[data-switch]"));
}

for (const button of document.querySelectorAll(".switch")) {
  button.addEventListener("click", async () => {
    // With the ESP32 board connected, the board switches and then sends the event "switch".
    const sent = await invoke("press", { effect: button.dataset.effect });
    if (!sent) setSwitch(button, button.ariaPressed === "false");
  });
}

$("play").addEventListener("click", async () => {
  if (playing) return invoke("stop");
  setPlaying(true);
  show("Playing");
  await invoke("start", { driver: $("driver").value, buffer: Number($("buffer").value) || null });
});

async function setup() {
  await window.__TAURI__.event.listen("stopped", ({ payload: error }) => {
    setPlaying(false);
    show(error ?? "Stopped", Boolean(error));
  });
  await window.__TAURI__.event.listen("switch", ({ payload: [effect, on] }) => {
    $("buttons").hidden = false;
    // The board also has a button for the flanger, which does not exist here yet.
    const button = document.querySelector(`[data-effect=${effect}]`);
    if (button) setSwitch(button, on);
  });
  await window.__TAURI__.event.listen("buttons-gone", () => { $("buttons").hidden = true; });
  await invoke("find_buttons");
  const drivers = await invoke("drivers");
  for (const name of drivers) $("driver").add(new Option(name));
  $("play").disabled = drivers.length === 0;
  show(drivers.length ? "Start with the volume low. A microphone next to speakers can feed back." : "No ASIO driver found. Connect your audio interface and restart the app.", !drivers.length);
}
setup().catch(error => show(String(error), true));
