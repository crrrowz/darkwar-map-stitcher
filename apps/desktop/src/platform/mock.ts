import type { Platform } from "./types";

/** Mock data for `pnpm dev:web` and tests. Shapes match `src/lib/ipc.ts`. */
export const MOCK_WINDOWS = [
  {
    id: "0x000A0B12",
    title: "Dark War Survival",
    processName: "DarkWarSurvival.exe",
    clientSize: { width: 1920, height: 1080 },
  },
  {
    id: "0x00030F44",
    title: "Google Chrome",
    processName: "chrome.exe",
    clientSize: { width: 1600, height: 900 },
  },
  {
    id: "0x00051C20",
    title: "OBS Studio",
    processName: "obs64.exe",
    clientSize: { width: 1280, height: 720 },
  },
  {
    id: "0x0002A7D8",
    title: "Discord",
    processName: "Discord.exe",
    clientSize: { width: 1180, height: 760 },
  },
];

const handlers: Record<string, (args?: Record<string, unknown>) => unknown> = {
  list_windows: () => MOCK_WINDOWS,
  save_test_frame: (args) => {
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const win = MOCK_WINDOWS.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    return {
      path: "output/debug/mock-20261204-120000.bmp",
      width: win.clientSize.width,
      height: win.clientSize.height,
    };
  },
  stitch: (args) => {
    const id = typeof args?.captureId === "string" ? args.captureId : "";
    if (!id || id.includes("/") || id.includes("\\") || id.includes("..")) {
      throw { code: "invalid", message: `mock: invalid captureId ${id}` };
    }
    return {
      width: 6000,
      height: 4000,
      pyramidLevels: 14,
    };
  },
  open_output: (args) => {
    const id = typeof args?.captureId === "string" ? args.captureId : "";
    if (!id || id.includes("/") || id.includes("\\") || id.includes("..")) {
      throw { code: "invalid", message: `mock: invalid captureId ${id}` };
    }
    return undefined;
  },
};

export const mockPlatform: Platform = {
  kind: "web",
  isAvailable: () => false,
  invoke: async <T>(command: string, args?: Record<string, unknown>) => {
    await new Promise((r) => setTimeout(r, 300));
    const handler = handlers[command];
    if (!handler) {
      throw { code: "not_implemented", message: `mock: ${command}` };
    }
    return handler(args) as T;
  },
  listen: () => () => {},
};
