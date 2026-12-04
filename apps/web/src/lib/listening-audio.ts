// Estimated fundamental frequency from the first local minimum of the YIN difference
// function. The browser resamples to 8 kHz before analysis. Ignore unvoiced frames.
const RATE = 8000;
const HOP = 160;
const WINDOW = 320;

function framePitch(signal: Float32Array, start: number): number | undefined {
  const maxLag = RATE / 50;
  let prev = 1;
  let sum = 0;
  for (let lag = 1; lag <= maxLag; lag++) {
    let difference = 0;
    for (let i = start; i < start + WINDOW; i++) {
      const delta = (signal[i] ?? 0) - (signal[i + lag] ?? 0);
      difference += delta * delta;
    }
    sum += difference;
    const normalized = sum > 0 ? (difference * lag) / sum : 1;
    if (lag > RATE / 400 && prev < 0.12 && normalized >= prev) {
      return RATE / (lag - 1);
    }
    prev = normalized;
  }
}

export function measurePassage(signal: Float32Array) {
  const energies: number[] = [];
  let peak = 0;
  for (let start = 0; start + HOP <= signal.length; start += HOP) {
    let energy = 0;
    for (let i = start; i < start + HOP; i++) energy += (signal[i] ?? 0) ** 2;
    energies.push(energy / HOP);
    peak = Math.max(peak, energy / HOP);
  }
  let total = 0,
    active = 0,
    silentFrames = 0,
    pauseSeconds = 0;
  const pitches: number[] = [];
  energies.forEach((energy, frame) => {
    if (peak === 0 || energy <= peak * 0.0001) {
      silentFrames++;
      return;
    }
    if (active && (silentFrames * HOP) / RATE >= 0.15) pauseSeconds += (silentFrames * HOP) / RATE;
    silentFrames = 0;
    active++;
    total += energy;
    const start = frame * HOP;
    if (start + WINDOW + RATE / 50 <= signal.length) {
      const hz = framePitch(signal, start);
      if (hz !== undefined) pitches.push(hz);
    }
  });
  pitches.sort((a, b) => a - b);
  return {
    rms: active ? Math.sqrt(total / active) : 0,
    pitch: pitches[Math.floor(pitches.length / 2)],
    pauseSeconds,
  };
}

export async function analyzeRecording(url: string) {
  const response = await fetch(url);
  if (!response.ok) throw new Error("The recording could not be loaded for measurement.");
  const context = new OfflineAudioContext(1, 1, RATE);
  const buffer = await context.decodeAudioData(await response.arrayBuffer());
  const mono = new Float32Array(buffer.length);
  for (let channel = 0; channel < buffer.numberOfChannels; channel++) {
    const samples = buffer.getChannelData(channel);
    for (let i = 0; i < mono.length; i++)
      mono[i] = (mono[i] ?? 0) + (samples[i] ?? 0) / buffer.numberOfChannels;
  }
  return measurePassage(mono);
}
