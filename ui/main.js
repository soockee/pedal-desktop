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
  knob.parentElement.querySelector("output").textContent = knob.value + (knob.dataset.unit ?? "");
  invoke("turn", { knob: knob.dataset.knob, value: off ? 0 : knob.valueAsNumber }).catch(error => show(error, true));
}

for (const knob of document.querySelectorAll("[data-knob]")) {
  knob.addEventListener("input", () => send(knob));
  send(knob);
}

for (const button of document.querySelectorAll(".switch")) {
  button.addEventListener("click", () => {
    const on = button.ariaPressed === "false";
    button.ariaPressed = String(on);
    button.textContent = on ? "On" : "Off";
    send(button.closest(".pedal").querySelector("[data-switch]"));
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
  const drivers = await invoke("drivers");
  for (const name of drivers) $("driver").add(new Option(name));
  $("play").disabled = drivers.length === 0;
  show(drivers.length ? "Start with the volume low. A microphone next to speakers can feed back." : "No ASIO driver found. Connect your audio interface and restart the app.", !drivers.length);
}
setup().catch(error => show(String(error), true));
