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

// Lending this GPU, shown in the chooser window only.
const lending = document.getElementById("lending");
const lendStatus = document.getElementById("lend-status");
const lendError = document.getElementById("lend-error");
const stopLending = document.getElementById("stop-lending");

function describe(view) {
  if (!view) return "This computer is not lending its GPU.";
  const now = view.status;
  switch (now.state) {
    case "connected":
      return `Lending this GPU to ${view.hub}, which calls this computer ${now.name}.`;
    case "connecting":
      return `Connecting to ${view.hub}…`;
    case "retrying":
      return `Not connected to ${view.hub} (${now.error}). Trying again.`;
    case "refused":
      return `${view.hub} refused this computer: ${now.error}`;
    default:
      return "Stopped lending.";
  }
}

async function showLending() {
  try {
    const view = await invoke("lending");
    lendStatus.textContent = describe(view);
    stopLending.hidden = !view;
    if (view && !document.getElementById("hub").value) {
      document.getElementById("hub").value = view.hub;
    }
  } catch (problem) {
    lendError.textContent = String(problem);
  }
}

document.getElementById("lend").addEventListener("submit", async (event) => {
  event.preventDefault();
  lendError.textContent = "";
  lendStatus.textContent = "Checking the server…";
  try {
    await invoke("lend", {
      hub: document.getElementById("hub").value,
      token: document.getElementById("token").value,
    });
    document.getElementById("token").value = "";
  } catch (problem) {
    lendError.textContent = String(problem);
  }
  showLending();
});

stopLending.addEventListener("click", async () => {
  lendError.textContent = "";
  try {
    await invoke("stop_lending");
  } catch (problem) {
    lendError.textContent = String(problem);
  }
  showLending();
});

if (choosing) {
  status.textContent = "Choosing applies at once and restarts NarratorForge's window.";
  choices.hidden = false;
  lending.hidden = false;
  showLending();
  setInterval(showLending, 2000);
} else {
  poll();
}
