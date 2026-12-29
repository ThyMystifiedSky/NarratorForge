import { afterEach, describe, expect, it, vi } from "vitest";

import { canPickNatively, pickFolder } from "@/lib/desktop";

type Bridged = Window & { __TAURI__?: unknown };

afterEach(() => {
  delete (window as Bridged).__TAURI__;
});

describe("desktop bridge", () => {
  it("is absent in an ordinary browser", async () => {
    expect(canPickNatively()).toBe(false);
    expect(await pickFolder()).toBeNull();
  });

  it("asks the desktop app for a folder", async () => {
    const invoke = vi.fn(async () => "D:\\Audiobooks");
    (window as Bridged).__TAURI__ = { core: { invoke } };
    expect(canPickNatively()).toBe(true);
    expect(await pickFolder()).toBe("D:\\Audiobooks");
    expect(invoke).toHaveBeenCalledWith("pick_folder");
  });
});
