/** The NarratorForge desktop window, when this page is shown inside it. */
interface DesktopBridge {
  core: { invoke: <T>(command: string, args?: Record<string, unknown>) => Promise<T> };
}

function bridge(): DesktopBridge | undefined {
  return (window as { __TAURI__?: DesktopBridge }).__TAURI__;
}

/** Whether a native folder dialog is available: only in the desktop app on this computer. */
export function canPickNatively(): boolean {
  return bridge() !== undefined;
}

/** Opens the system's folder dialog; null when cancelled or outside the desktop app. */
export async function pickFolder(): Promise<string | null> {
  const desktop = bridge();
  return desktop ? desktop.core.invoke<string | null>("pick_folder") : null;
}
