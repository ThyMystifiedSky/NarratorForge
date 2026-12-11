import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "–";
  if (seconds < 60) return `${seconds.toFixed(1)} s`;
  const total = Math.round(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  return h > 0 ? `${h} h ${m} min` : `${m} min ${s} s`;
}

export function formatMib(mib: number | null | undefined): string {
  if (mib === null || mib === undefined) return "–";
  if (mib >= 1024 * 1024) return `${(mib / 1024 / 1024).toFixed(2)} TB`;
  return mib >= 1024 ? `${(mib / 1024).toFixed(1)} GB` : `${mib} MB`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return formatMib(Math.round(bytes / 1024 / 1024));
}

export function formatTime(ms: number): string {
  return new Date(ms).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

const sampleRejections: Record<string, string> = {
  low_confidence: "low text match",
  uncertain_boundary: "uncertain clip boundary",
  too_short: "clip too short",
  too_long: "clip too long",
  quoted_training: "dialogue held out of narration training",
  character_reference: "reserved for the character cast",
};

export function sampleRejectionLabel(reason: string, source: "ebook" | "transcript"): string {
  if (reason === "low_confidence" && source === "transcript") return "a word is uncertain";
  return sampleRejections[reason] ?? reason;
}

/** Compares narrator names the way the server does: ignoring ASCII case and outer spaces. */
export function sameName(a: string, b: string): boolean {
  const fold = (text: string) => text.trim().replace(/[A-Z]/g, (c) => c.toLowerCase());
  return fold(a) === fold(b);
}
