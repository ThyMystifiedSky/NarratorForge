// The start page: shows startup progress, then hands the window to NarratorForge.
// Also the "choose where it runs" window, opened from the notification-area icon.
const { invoke } = window.__TAURI__.core;

const status = document.getElementById("status");
const choices = document.getElementById("choices");
const error = document.getElementById("error");
const address = document.getElementById("address");
const choosing = new URLSearchParams(location.search).has("choose");

function busy(on) {
  for (const button of document.querySelectorAll("button")) button.disabled = on;
}

async function run(action) {
  error.textContent = "";
  busy(true);
  try {
    await action();
  } catch (problem) {
    error.textContent = String(problem);
    busy(false);
  }
}

document.getElementById("here").addEventListener("click", () => {
  status.textContent = "Switching to this computer…";
  run(() => invoke("use_this_computer"));
});

document.getElementById("server").addEventListener("submit", (event) => {
  event.preventDefault();
  status.textContent = "Connecting…";
  run(() => invoke("connect", { server: address.value }));
});

async function poll() {
  const now = await invoke("status");
  if (now.state === "ready") {
    location.replace(now.url);
    return;
  }
  if (now.state === "failed") {
    status.textContent = now.message;
    if (now.server) address.value = now.server;
    choices.hidden = false;
    return;
  }
  status.textContent = `${now.message}…`;
  setTimeout(poll, 400);
}

if (choosing) {
  status.textContent = "Choosing applies at once and restarts NarratorForge's window.";
  choices.hidden = false;
} else {
  poll();
}
